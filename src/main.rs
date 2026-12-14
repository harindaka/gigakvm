mod ddc;
mod edid;

use anyhow::{anyhow, bail, Result};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};

use ddc::{Ddc, VcpValue};
use edid::DisplayInfo;

/// Gigabyte's vendor extension code for "select source" (0 = HDMI-1,
/// 1 = HDMI-2, 2 = DP, 3 = Type-C).
const VENDOR_SOURCE: u8 = 0x2D;

/// Gigabyte's vendor extension code for "KVM switch device"
/// (0 = USB-B upstream, 1 = Type-C upstream).
const VENDOR_KVM: u8 = 0x69;

#[derive(Parser)]
#[command(
    name = "gigakvm",
    version,
    about = "Switch the built-in KVM and inputs on Gigabyte M32-series monitors via DDC/CI",
    arg_required_else_help = true
)]
struct Cli {
    /// I2C device to use (for example /dev/i2c-18). Auto-detected when omitted.
    #[arg(short = 'b', long, global = true, value_name = "PATH")]
    bus: Option<PathBuf>,

    /// Pick the display whose model name contains this text (for example M32QC).
    #[arg(short = 'm', long, global = true, value_name = "TEXT")]
    model: Option<String>,

    /// Print the DDC/CI packet instead of sending it.
    #[arg(long, global = true)]
    dry_run: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List DDC/CI displays found on the I2C buses.
    List,

    /// Read the current MCCS input source (VCP 0x60).
    Get,

    /// Switch the monitor's built-in KVM, like pressing the KVM button.
    Kvm {
        #[command(subcommand)]
        target: KvmTarget,
    },

    /// Switch the video input using Gigabyte's source selector.
    Input {
        /// hdmi1, hdmi2, dp, usbc, or a raw hex value 0..3.
        #[arg(value_name = "SOURCE")]
        source: String,
    },

    /// Send a raw MCCS VCP Set command (code and value are hex).
    #[command(name = "setvcp")]
    SetVcp {
        #[arg(value_parser = parse_hex_u8, value_name = "CODE")]
        code: u8,
        #[arg(value_parser = parse_hex_u16, value_name = "VALUE")]
        value: u16,
    },

    /// Read an MCCS VCP feature (code is hex).
    #[command(name = "getvcp")]
    GetVcp {
        #[arg(value_parser = parse_hex_u8, value_name = "CODE")]
        code: u8,
    },

    /// Send a raw Gigabyte vendor extension (VCP 0xE0) payload in hex.
    Vendor {
        /// Bytes after the 0xE0 code, for example `69 00 01` for Type-C.
        #[arg(
            value_parser = parse_hex_u8,
            num_args = 1..=5,
            required = true,
            value_name = "BYTE"
        )]
        bytes: Vec<u8>,
    },
}

#[derive(Subcommand)]
enum KvmTarget {
    /// Switch to the USB-B upstream (vendor payload 69 00 00).
    #[command(alias = "b")]
    UsbB,

    /// Switch to the USB-C / Type-C upstream (vendor payload 69 00 01).
    #[command(alias = "c", alias = "usbc", alias = "usb-c")]
    TypeC,
}

fn main() {
    let cli = Cli::parse();
    if let Err(error) = run(cli) {
        eprintln!("gigakvm: {error:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    let Cli {
        bus,
        model,
        dry_run,
        command,
    } = cli;

    match command {
        Command::List => list(),

        Command::Get => {
            let (display, mut ddc) = open(bus.as_deref(), model.as_deref())?;
            show_vcp(&display, 0x60, ddc.get_vcp(0x60)?);
            Ok(())
        }

        Command::GetVcp { code } => {
            let (display, mut ddc) = open(bus.as_deref(), model.as_deref())?;
            show_vcp(&display, code, ddc.get_vcp(code)?);
            Ok(())
        }

        Command::SetVcp { code, value } => {
            let (display, mut ddc) = open(bus.as_deref(), model.as_deref())?;
            let packet = ddc.set_vcp(code, value, dry_run)?;
            report(
                dry_run,
                &display,
                format!("VCP 0x{code:02x} = 0x{value:04x}"),
                &packet,
            );
            Ok(())
        }

        Command::Input { source } => {
            let value = gigabyte_source(&source)?;
            let (display, mut ddc) = open(bus.as_deref(), model.as_deref())?;
            let packet = ddc.vendor(&[VENDOR_SOURCE, 0x00, value], dry_run)?;
            report(dry_run, &display, format!("video input -> {source}"), &packet);
            Ok(())
        }

        Command::Vendor { bytes } => {
            let (display, mut ddc) = open(bus.as_deref(), model.as_deref())?;
            let packet = ddc.vendor(&bytes, dry_run)?;
            report(dry_run, &display, format!("vendor 0xE0 {}", hex(&bytes)), &packet);
            Ok(())
        }

        Command::Kvm { target } => {
            let (label, payload) = match target {
                KvmTarget::UsbB => ("USB-B", [VENDOR_KVM, 0x00, 0x00]),
                KvmTarget::TypeC => ("Type-C", [VENDOR_KVM, 0x00, 0x01]),
            };

            let (display, mut ddc) = open(bus.as_deref(), model.as_deref())?;
            let packet = ddc.vendor(&payload, dry_run)?;
            report(dry_run, &display, format!("KVM -> {label}"), &packet);
            Ok(())
        }
    }
}

fn open(bus: Option<&Path>, model: Option<&str>) -> Result<(DisplayInfo, Ddc)> {
    let display = edid::pick(bus, model)?;
    let ddc = Ddc::open(&display.bus)?;
    Ok((display, ddc))
}

fn list() -> Result<()> {
    let displays = edid::scan();
    if displays.is_empty() {
        bail!(
            "no DDC/CI display found on any /dev/i2c-* bus; is the monitor \
             connected and powered on?"
        );
    }

    for display in displays {
        match display.serial {
            Some(serial) => println!(
                "{}\t{}\t{}\t{}",
                display.bus.display(),
                display.manufacturer,
                display.model,
                serial
            ),
            None => println!(
                "{}\t{}\t{}",
                display.bus.display(),
                display.manufacturer,
                display.model
            ),
        }
    }

    Ok(())
}

fn show_vcp(display: &DisplayInfo, code: u8, value: VcpValue) {
    println!("{}", display.label());
    println!(
        "  VCP 0x{code:02x}: current=0x{:04x} max=0x{:04x} type=0x{:02x}",
        value.current, value.max, value.ty
    );
}

fn report(dry_run: bool, display: &DisplayInfo, action: String, packet: &[u8]) {
    if dry_run {
        println!("dry-run: {action} on {}", display.label());
        println!("         packet: {}", hex(packet));
    } else {
        println!("{action} on {}", display.label());
    }
}

fn gigabyte_source(input: &str) -> Result<u8> {
    let lowered = input.to_ascii_lowercase();
    let value = match lowered.as_str() {
        "hdmi1" | "hdmi-1" => 0,
        "hdmi2" | "hdmi-2" => 1,
        "dp" | "dp1" | "dp-1" | "displayport" => 2,
        "usbc" | "usb-c" | "type-c" | "typec" => 3,
        other => parse_hex_u8(other).map_err(|_| {
            anyhow!(
                "unknown input '{input}' (try hdmi1, hdmi2, dp, usbc, or a hex value 0..3)"
            )
        })?,
    };

    if value > 3 {
        bail!(
            "Gigabyte's source selector expects 0..3 (HDMI-1, HDMI-2, DP, Type-C), got {value}"
        );
    }

    Ok(value)
}

fn parse_hex_u8(input: &str) -> Result<u8, String> {
    let text = input.trim();
    let text = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    u8::from_str_radix(text, 16).map_err(|_| format!("'{input}' is not a hex byte"))
}

fn parse_hex_u16(input: &str) -> Result<u16, String> {
    let text = input.trim();
    let text = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    u16::from_str_radix(text, 16).map_err(|_| format!("'{input}' is not a hex value"))
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}
