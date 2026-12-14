//! EDID reading and DDC/CI monitor discovery.

use anyhow::{anyhow, bail, Result};
use i2cdev::core::I2CDevice;
use i2cdev::linux::LinuxI2CDevice;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

const EDID_ADDR: u16 = 0x50;
const EDID_LEN: usize = 128;
const EDID_HEADER: [u8; 8] = [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];

#[derive(Clone, Debug)]
pub struct DisplayInfo {
    pub bus: PathBuf,
    pub manufacturer: String,
    pub model: String,
    pub serial: Option<String>,
}

impl DisplayInfo {
    pub fn label(&self) -> String {
        format!("{} {} ({})", self.manufacturer, self.model, self.bus.display())
    }
}

/// Every numeric `/dev/i2c-N` node, in bus order.
fn i2c_buses() -> Vec<PathBuf> {
    let mut buses: Vec<(u32, PathBuf)> = match fs::read_dir("/dev") {
        Ok(entries) => entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let name = name.to_str()?;
                let index = name.strip_prefix("i2c-")?.parse::<u32>().ok()?;
                Some((index, PathBuf::from("/dev").join(name)))
            })
            .collect(),
        Err(_) => Vec::new(),
    };

    buses.sort_by_key(|(index, _)| *index);
    buses.into_iter().map(|(_, path)| path).collect()
}

/// Read the base EDID block from an I2C bus.
pub fn read_edid(bus: &Path) -> Result<[u8; EDID_LEN]> {
    let mut dev = LinuxI2CDevice::new(bus, EDID_ADDR)
        .map_err(|e| anyhow!("cannot open {}: {e}", bus.display()))?;

    dev.write(&[0x00])
        .map_err(|e| anyhow!("EDID address write failed: {e}"))?;
    sleep(Duration::from_millis(10));

    let mut edid = [0u8; EDID_LEN];
    if dev.read(&mut edid).is_err() {
        // Some adapters reject a single 128-byte transfer. Read it in
        // 32-byte EEPROM blocks instead.
        for offset in (0..EDID_LEN).step_by(32) {
            dev.write(&[offset as u8])
                .map_err(|e| anyhow!("EDID address write failed: {e}"))?;
            sleep(Duration::from_millis(2));

            let mut chunk = [0u8; 32];
            dev.read(&mut chunk)
                .map_err(|e| anyhow!("EDID block read failed: {e}"))?;
            edid[offset..offset + 32].copy_from_slice(&chunk);
        }
    }

    if edid[..8] != EDID_HEADER[..] {
        bail!("no valid EDID (header {:02x?})", &edid[..8]);
    }

    Ok(edid)
}

/// Probe every I2C bus and return the displays that answer with a valid EDID.
pub fn scan() -> Vec<DisplayInfo> {
    let mut displays = Vec::new();

    for bus in i2c_buses() {
        if let Ok(edid) = read_edid(&bus) {
            let (manufacturer, model, serial) = parse_edid(&edid);
            displays.push(DisplayInfo {
                bus,
                manufacturer,
                model,
                serial,
            });
        }
    }

    displays
}

/// Pick the monitor to talk to.
///
/// An explicit bus always wins. Otherwise prefer a Gigabyte display, or use
/// `model` to narrow it down.
pub fn pick(bus: Option<&Path>, model: Option<&str>) -> Result<DisplayInfo> {
    if let Some(bus) = bus {
        let (manufacturer, model_name, serial) = match read_edid(bus) {
            Ok(edid) => parse_edid(&edid),
            Err(error) => {
                eprintln!(
                    "warning: could not read EDID from {}: {error}",
                    bus.display()
                );
                ("unknown".to_string(), bus.display().to_string(), None)
            }
        };

        return Ok(DisplayInfo {
            bus: bus.to_path_buf(),
            manufacturer,
            model: model_name,
            serial,
        });
    }

    let displays = scan();
    if displays.is_empty() {
        bail!(
            "no DDC/CI display found on any /dev/i2c-* bus; is the monitor \
             connected and powered on?"
        );
    }

    if let Some(needle) = model {
        let needle = needle.to_ascii_lowercase();
        let matches: Vec<_> = displays
            .iter()
            .filter(|display| display.model.to_ascii_lowercase().contains(&needle))
            .cloned()
            .collect();
        return only(matches, "model");
    }

    let gigabyte: Vec<_> = displays
        .iter()
        .filter(|display| display.manufacturer.eq_ignore_ascii_case("GBT"))
        .cloned()
        .collect();
    if !gigabyte.is_empty() {
        return only(gigabyte, "Gigabyte");
    }

    if displays.len() == 1 {
        return Ok(displays.into_iter().next().unwrap());
    }

    bail!(
        "multiple displays found and none is a Gigabyte monitor:\n{}\n\
         use --model or --bus to choose one",
        list(&displays)
    );
}

fn only(mut displays: Vec<DisplayInfo>, what: &str) -> Result<DisplayInfo> {
    if displays.is_empty() {
        bail!("no display matched the {what} filter");
    }
    if displays.len() > 1 {
        bail!(
            "the {what} filter matched multiple displays:\n{}\n\
             use --bus to choose one",
            list(&displays)
        );
    }
    Ok(displays.remove(0))
}

fn list(displays: &[DisplayInfo]) -> String {
    displays
        .iter()
        .map(|display| format!("  {}", display.label()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_edid(edid: &[u8; EDID_LEN]) -> (String, String, Option<String>) {
    let manufacturer = decode_manufacturer(&edid[8..10]);
    let mut model = String::new();
    let mut serial = None;

    for offset in [54, 72, 90, 108] {
        let descriptor = &edid[offset..offset + 18];
        if descriptor[0] == 0 && descriptor[1] == 0 && descriptor[2] == 0 {
            match descriptor[3] {
                0xFC => model = descriptor_text(&descriptor[5..18]),
                0xFF => serial = Some(descriptor_text(&descriptor[5..18])),
                _ => {}
            }
        }
    }

    (manufacturer, model, serial)
}

/// Decode the three-letter PNP manufacturer ID (e.g. `GBT` for Gigabyte).
fn decode_manufacturer(bytes: &[u8]) -> String {
    let raw = u16::from_be_bytes([bytes[0], bytes[1]]);
    let letters = [(raw >> 10) & 0x1F, (raw >> 5) & 0x1F, raw & 0x1F];

    letters
        .iter()
        .map(|&value| {
            if (1..=26).contains(&value) {
                (b'A' + value as u8 - 1) as char
            } else {
                '?'
            }
        })
        .collect()
}

fn descriptor_text(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0x0A || byte == 0x00)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_gigabyte_pnp_id() {
        assert_eq!(decode_manufacturer(&[0x1C, 0x54]), "GBT");
    }

    #[test]
    fn trims_descriptor_text() {
        let text = *b"M32QC\n            ";
        assert_eq!(descriptor_text(&text), "M32QC");
    }
}
