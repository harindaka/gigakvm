# gigakvm

Tiny Rust CLI to flip the **built-in KVM switch** on Gigabyte M32-series
monitors (built and tested on an **M32QC**) over DDC/CI, without touching the
OSD.

Detected, read, and written successfully against an M32QC on `/dev/i2c-18`:
EDID detection, VCP reads (brightness, contrast, input source), and VCP writes.
The KVM command uses the vendor code documented for the identical Gigabyte
Realtek/OSD Sidekick platform (M32U family); use `--dry-run` and the raw
`vendor` command if your firmware differs.

Switching the KVM changes both the USB upstream (USB-B ↔ USB-C) and the video
input bound to it in the monitor's KVM Wizard — exactly like pressing the KVM
button on the monitor.

## What it does

Gigabyte's OSD Sidekick platform exposes extra controls through the DDC/CI
vendor-extension VCP `0xE0`. The KVM device is sub-command `0x69`:

| KVM side | Vendor payload (after `0xE0`) |
|---|---|
| USB-B upstream | `69 00 00` |
| USB-C upstream | `69 00 01` |

`gigakvm kvm usb-b` and `gigakvm kvm type-c` send those payloads on the
monitor's I2C bus. The video input follows according to the monitor's
**KVM Wizard** binding (OSD → KVM Wizard → set which input is bound to USB-B
and which to USB-C).

The tool also supports Gigabyte's source-selector vendor command (`0x2D`),
standard MCCS VCP commands, and raw vendor payloads for probing firmware that
differs from the documented codes.

## Windows (PowerShell)

Windows cannot carry Gigabyte's multi-byte KVM vendor command through the
standard DDC/CI API, so there is a PowerShell alternative that drives the same
command over the monitor's USB HID bridge:
**[src/windows/README.md](src/windows/README.md)**.

## Requirements

- Linux with `/dev/i2c-*` (the `i2c-dev` kernel module; loaded automatically on
  Bazzite/Fedora when a GPU DDC bus is present).
- Read/write access to the monitor's I2C bus.

On this Bazzite host, `/dev/i2c-18` already grants access through the
`uaccess` ACL installed by ddcutil's udev rule, so no extra setup is needed:

```
$ ls -l /dev/i2c-18
crw-rw----+ 1 root root 89, 18 ... /dev/i2c-18
$ getfacl /dev/i2c-18
user:harindaka:rw-
```

If your user does not have access, install a udev rule (recommended) or add
yourself to an `i2c` group:

```bash
sudo tee /etc/udev/rules.d/60-gigakvm-i2c.rules >/dev/null <<'EOF'
SUBSYSTEM=="i2c-dev", KERNEL=="i2c-[0-9]*", ATTRS{class}=="0x03*", TAG+="uaccess"
EOF
sudo udevadm control --reload
sudo udevadm trigger
```

Log out/in if you use group membership instead. `uaccess` applies to the user
logged into the graphical session; use the group method (or `sudo`) if you
need access from a service or SSH session.

## Build

Rust and cargo are available through Docker here, so the included script
builds in the `rust:1-slim` image and copies the binary back out:

```bash
./build.sh          # -> ./gigakvm
```

Native build, if cargo is installed on the host:

```bash
cargo build --release
# target/release/gigakvm
```

Install it somewhere on your `PATH`:

```bash
install -Dm755 gigakvm ~/.local/bin/gigakvm
```

## Usage

```
$ ./gigakvm list
/dev/i2c-14	SDC	ATNA60HU01-0
/dev/i2c-18	GBT	M32QC	22020B007725
```

The monitor is auto-detected by EDID (Gigabyte PNP ID `GBT`). Use `--bus` or
`--model` if you have more than one.

```bash
# Switch the built-in KVM to the other computer
gigakvm kvm type-c        # USB-C upstream
gigakvm kvm usb-b         # USB-B upstream

# Read the current standard input source (VCP 0x60)
gigakvm get

# Switch video input only (Gigabyte source selector)
gigakvm input hdmi1       # 0
gigakvm input hdmi2       # 1
gigakvm input dp          # 2
gigakvm input usbc        # 3

# Standard MCCS VCP access
gigakvm setvcp 0x60 0x11  # set input source directly
gigakvm getvcp 0x10       # read brightness
gigakvm getvcp 0x60       # read input source

# Probe a raw vendor payload (bytes after VCP 0xE0)
gigakvm vendor 69 00 01

# See the exact DDC/CI packet without sending it
gigakvm --dry-run kvm type-c
```

Example:

```
$ ./gigakvm --dry-run kvm type-c
dry-run: KVM -> Type-C on GBT M32QC (/dev/i2c-18)
         packet: 51 85 03 e0 69 00 01 31
```

### Options

| Option | Meaning |
|---|---|
| `-b, --bus <PATH>` | Force an I2C device, e.g. `/dev/i2c-18` |
| `-m, --model <TEXT>` | Only match displays whose model contains `TEXT` |
| `--dry-run` | Print the DDC/CI packet instead of sending it |

## Hotkey setup (Bazzite)

Each computer gets the side it wants to switch **to**. For this host
(HDMI + USB-B upstream), bind a key to `gigakvm kvm type-c`. On the other
computer (USB-C upstream), bind the same key to `gigakvm kvm usb-b`.

**KDE Plasma** (Bazzite's default desktop):

System Settings → Keyboard → Shortcuts → Add New → Command or Script →
`/home/you/.local/bin/gigakvm kvm type-c` → assign a key such as `Ctrl+Alt+K`.

**GNOME**:

Settings → Keyboard → View and Customize Shortcuts → Custom Shortcuts → add
the absolute path.

**Sway / Hyprland**:

```
# sway
bindsym Ctrl+Mod1+k exec ~/.local/bin/gigakvm kvm type-c

# Hyprland
bind = CTRL ALT, K, exec, ~/.local/bin/gigakvm kvm type-c
```

Use the absolute path: desktop shortcut runners often do not have
`~/.local/bin` in their `PATH`.

## Vendor codes

All values are payloads after VCP `0xE0`, from the Gigabyte Realtek/OSD
Sidekick protocol (documented for the M32U family; the M32QC shares the
platform):

| Sub-command | Meaning | Value |
|---|---|---|
| `0x69` | KVM switch device | `00` USB-B, `01` Type-C |
| `0x2D` | Video source | `00` HDMI-1, `01` HDMI-2, `02` DP, `03` Type-C |
| `0x6B` | Input bound to USB-B | `00` HDMI-1, `01` HDMI-2, `02` DP, `03` Type-C |
| `0x6C` | Input bound to USB-C | `00` HDMI-1, `01` HDMI-2, `02` DP, `03` Type-C |

The KVM command is write-only, so there is no reliable way to query the
current side. Use the explicit `usb-b` / `type-c` commands.

If your firmware does not react to `0x69`, use `gigakvm vendor ...` to probe
other sub-commands while watching the monitor. `--dry-run` prints the packet
so you can verify the checksum before sending.

## Caveats

- DDC/CI travels over the video cable. Once the monitor is switched to the
  other computer, this computer may no longer be able to reach the monitor over
  I2C — that is why each side needs its own hotkey.
- If there is no signal on the newly selected input, the M32QC may briefly show
  a black screen and fall back to the previous input (per the manual).
- `input` switches video only; `kvm` switches the USB upstream and the bound
  video input together.
- Settings can be saved to the monitor by pressing the OSD button; this tool
  writes volatile settings only.

## License

MIT
