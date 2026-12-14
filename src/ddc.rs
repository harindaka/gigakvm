//! Minimal DDC/CI (MCCS) transport over Linux `i2c-dev`.
//!
//! DDC/CI frames are: source address, length (bit 7 set for host -> monitor),
//! payload, then an XOR checksum. Both the MCCS commands and Gigabyte's
//! vendor extension live on I2C slave address 0x37.

use anyhow::{anyhow, bail, Context, Result};
use i2cdev::core::I2CDevice;
use i2cdev::linux::LinuxI2CDevice;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

/// 7-bit I2C slave address used by DDC/CI.
pub const DDC_ADDR: u16 = 0x37;

/// VCP code Gigabyte uses for its extension commands.
pub const VENDOR_VCP: u8 = 0xE0;

const HOST_SOURCE: u8 = 0x51;
const I2C_WRITE_ADDR: u8 = (DDC_ADDR as u8) << 1;
const I2C_READ_ADDR: u8 = ((DDC_ADDR as u8) << 1) | 1;
const REPLY_LEN: usize = 11;

const VCP_GET: u8 = 0x01;
const VCP_REPLY: u8 = 0x02;
const VCP_SET: u8 = 0x03;

#[derive(Debug, Clone, Copy)]
pub struct VcpValue {
    pub ty: u8,
    pub max: u16,
    pub current: u16,
}

pub struct Ddc {
    dev: LinuxI2CDevice,
    bus: PathBuf,
}

impl Ddc {
    pub fn open(bus: &Path) -> Result<Self> {
        let dev = LinuxI2CDevice::new(bus, DDC_ADDR).map_err(|e| {
            anyhow!(
                "cannot open {} ({e}); on Linux you need read/write access to /dev/i2c-* \
                 (add your user to the i2c group or install a udev uaccess rule)",
                bus.display()
            )
        })?;
        Ok(Self {
            dev,
            bus: bus.to_path_buf(),
        })
    }

    /// Writes the standard MCCS "set VCP feature" command.
    pub fn set_vcp(&mut self, code: u8, value: u16, dry_run: bool) -> Result<Vec<u8>> {
        let packet = encode(&[VCP_SET, code, (value >> 8) as u8, value as u8]);
        if !dry_run {
            self.send(&packet)?;
        }
        Ok(packet)
    }

    /// Writes a Gigabyte vendor extension: VCP 0xE0 followed by `payload`.
    ///
    /// Example: the KVM switch uses `[0x69, 0x00, 0x00]` (USB-B) and
    /// `[0x69, 0x00, 0x01]` (Type-C).
    pub fn vendor(&mut self, payload: &[u8], dry_run: bool) -> Result<Vec<u8>> {
        let mut data = Vec::with_capacity(payload.len() + 2);
        data.push(VCP_SET);
        data.push(VENDOR_VCP);
        data.extend_from_slice(payload);
        let packet = encode(&data);
        if !dry_run {
            self.send(&packet)?;
        }
        Ok(packet)
    }

    pub fn get_vcp(&mut self, code: u8) -> Result<VcpValue> {
        let packet = encode(&[VCP_GET, code]);
        self.send(&packet)?;

        let mut reply = [0u8; REPLY_LEN];
        self.dev
            .read(&mut reply)
            .map_err(|e| anyhow!("I2C read from {} failed: {e}", self.bus.display()))?;

        parse_reply(&reply).with_context(|| format!("reading VCP 0x{code:02x}"))
    }

    fn send(&mut self, packet: &[u8]) -> Result<()> {
        self.dev
            .set_slave_address(DDC_ADDR)
            .map_err(|e| anyhow!("cannot select DDC address on {}: {e}", self.bus.display()))?;
        self.dev
            .write(packet)
            .map_err(|e| anyhow!("I2C write to {} failed: {e}", self.bus.display()))?;

        // MCCS asks for a short gap before the next command. Harmless for the
        // one-shot CLI and gives the monitor time to act on the request.
        sleep(Duration::from_millis(60));
        Ok(())
    }
}

fn encode(payload: &[u8]) -> Vec<u8> {
    assert!(payload.len() <= 32, "DDC/CI payload too long");

    let mut packet = Vec::with_capacity(payload.len() + 3);
    packet.push(HOST_SOURCE);
    packet.push(0x80 | payload.len() as u8);
    packet.extend_from_slice(payload);

    let checksum = packet.iter().fold(I2C_WRITE_ADDR, |acc, &byte| acc ^ byte);
    packet.push(checksum);
    packet
}

fn parse_reply(reply: &[u8]) -> Result<VcpValue> {
    let len = (reply[1] & 0x7f) as usize;
    if reply[1] & 0x80 == 0 {
        bail!("invalid DDC/CI length byte 0x{:02x}", reply[1]);
    }
    if 2 + len + 1 > reply.len() || len < 8 {
        bail!("short DDC/CI reply (length byte {len})");
    }

    let payload = &reply[2..2 + len];
    if payload[0] != VCP_REPLY {
        bail!("unexpected DDC/CI opcode 0x{:02x}", payload[0]);
    }
    if payload[1] != 0 {
        bail!(
            "monitor rejected the request (DDC/CI result 0x{:02x})",
            payload[1]
        );
    }

    let checksum = reply[1..2 + len]
        .iter()
        .fold(I2C_READ_ADDR ^ HOST_SOURCE, |acc, &byte| acc ^ byte);
    if reply[2 + len] != checksum {
        bail!(
            "DDC/CI checksum mismatch (got 0x{:02x}, expected 0x{:02x})",
            reply[2 + len],
            checksum
        );
    }

    Ok(VcpValue {
        ty: payload[3],
        max: u16::from_be_bytes([payload[4], payload[5]]),
        current: u16::from_be_bytes([payload[6], payload[7]]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_kvm_usb_b() {
        assert_eq!(
            encode(&[0x03, 0xE0, 0x69, 0x00, 0x00]),
            vec![0x51, 0x85, 0x03, 0xE0, 0x69, 0x00, 0x00, 0x30]
        );
    }

    #[test]
    fn encodes_kvm_type_c() {
        assert_eq!(
            encode(&[0x03, 0xE0, 0x69, 0x00, 0x01]),
            vec![0x51, 0x85, 0x03, 0xE0, 0x69, 0x00, 0x01, 0x31]
        );
    }

    #[test]
    fn encodes_set_input_source() {
        assert_eq!(
            encode(&[0x03, 0x60, 0x00, 0x11]),
            vec![0x51, 0x84, 0x03, 0x60, 0x00, 0x11, 0xC9]
        );
    }
}
