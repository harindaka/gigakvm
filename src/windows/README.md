# Windows (PowerShell)

`gigakvm.ps1` switches the monitor's built-in KVM from Windows using only
PowerShell. It is the Windows equivalent of:

```bash
gigakvm kvm usb-b
gigakvm kvm type-c
```

## Why not `SetVCPFeature` / DDC/CI?

Windows' official monitor API (`SetVCPFeature` in `dxva2.dll`) sends standard
MCCS 16-bit VCP values. That is enough to switch the **video input**
(`VCP 0x60`), but Gigabyte's KVM command is a multi-byte vendor extension:

```
VCP 0xE0, sub-command 0x69, value 0x0000 (USB-B) or 0x0001 (Type-C)
```

The official API cannot carry that, so the KVM is controlled through the
monitor's **Realtek USB HID bridge** instead — the same interface OSD Sidekick
uses. `gbmonctl` lists the M32QC as supported and uses VID `0x0BDA`, PID
`0x1100`.

## Requirements

- Windows 10 or 11 with PowerShell 5.1+.
- The monitor's USB upstream (**USB-B or USB-C**) connected to this PC. HDMI or
  DisplayPort alone is not enough: the KVM's USB hub must be attached here for
  the HID device to exist.
- The Realtek HID device `VID_0BDA&PID_1100`. Check with:

```powershell
Get-PnpDevice -PresentOnly |
  Where-Object InstanceId -match 'VID_0BDA' |
  Format-Table Status, Class, FriendlyName, InstanceId
```

Look for a `HID-compliant vendor-defined device` under Human Interface Devices.

## Usage

From the repository root:

```powershell
# Switch the KVM to the USB-C upstream
powershell -NoProfile -ExecutionPolicy Bypass -File .\src\windows\gigakvm.ps1 -Side type-c

# Switch back to USB-B
powershell -NoProfile -ExecutionPolicy Bypass -File .\src\windows\gigakvm.ps1 -Side usb-b

# Show the HID path and packet without sending it
powershell -NoProfile -ExecutionPolicy Bypass -File .\src\windows\gigakvm.ps1 -Side type-c -DryRun
```

Or run it from this directory with `-File .\gigakvm.ps1`.

If you renamed or remapped the device, pass `-VendorId` / `-ProductId`.

## Notes

- The script is a single `.ps1` with no external binaries. `Add-Type` compiles
  inline C# P/Invoke declarations for `hid.dll`, `setupapi.dll` and
  `kernel32.dll`.
- The HID report is adapted from
  [flatmill/m32u-kvm-switch](https://github.com/flatmill/m32u-kvm-switch) and
  the protocol used by [kelvie/gbmonctl](https://github.com/kelvie/gbmonctl)
  (both MIT).
- After switching away from the Windows PC, the HID device disappears with the
  KVM's USB hub. That is expected. The reverse switch must be run from the
  other computer (or via the monitor's buttons).
- This is not a Docker solution: Docker Desktop on Windows runs a Linux VM and
  cannot reach the host's USB HID device or DDC/CI bus without complex USB
  passthrough.
