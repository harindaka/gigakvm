#requires -Version 5.1
<#
.SYNOPSIS
    Switch the built-in KVM on a Gigabyte M32-series monitor over USB HID.

.DESCRIPTION
    Windows' official DDC/CI API (SetVCPFeature) only sends standard 16-bit VCP
    values, so it cannot carry Gigabyte's multi-byte vendor command. The KVM is
    instead controlled through the monitor's Realtek USB HID bridge, using the
    same report as OSD Sidekick. This script is the Windows equivalent of
    `gigakvm kvm usb-b` / `gigakvm kvm type-c`.

    Requires the monitor's USB upstream (USB-B or USB-C) to be connected to this
    PC. The HID device is VID_0BDA&PID_1100 and is shared by the M32U, M32Q,
    M32QC, M28UC and M27Q according to the gbmonctl project.

.PARAMETER Side
    USB-B upstream (0) or Type-C upstream (1).

.PARAMETER VendorId
    HID vendor ID. Default 0x0BDA (Realtek).

.PARAMETER ProductId
    HID product ID. Default 0x1100.

.PARAMETER DryRun
    Print the report and packet without sending it.

.EXAMPLE
    .\gigakvm.ps1 -Side type-c

.EXAMPLE
    .\gigakvm.ps1 -Side usb-b -DryRun
#>
[CmdletBinding()]
param(
    [ValidateSet('usb-b', 'b', '0', 'type-c', 'c', '1')]
    [string]$Side = 'type-c',

    [int]$VendorId = 0x0BDA,
    [int]$ProductId = 0x1100,

    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'

# Win32 HID discovery + report writing. Adapted from:
#   https://github.com/flatmill/m32u-kvm-switch (MIT)
#   https://github.com/kelvie/gbmonctl (MIT)
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

public static class GigakvmHid
{
    private const uint DIGCF_DEVICEINTERFACE = 0x00000010;
    private const uint DIGCF_PRESENT = 0x00000002;
    private static readonly IntPtr INVALID_HANDLE_VALUE = new IntPtr(-1);

    [DllImport("hid.dll")]
    private static extern void HidD_GetHidGuid(out Guid hidGuid);

    [DllImport("setupapi.dll", SetLastError = true)]
    private static extern IntPtr SetupDiGetClassDevs(
        ref Guid classGuid, string enumerator, IntPtr hwndParent, uint flags);

    [DllImport("setupapi.dll", SetLastError = true)]
    private static extern bool SetupDiEnumDeviceInterfaces(
        IntPtr hDevInfo, IntPtr deviceInfoData, ref Guid interfaceClassGuid,
        uint memberIndex, ref SP_DEVICE_INTERFACE_DATA deviceInterfaceData);

    [DllImport("setupapi.dll", CharSet = CharSet.Auto, SetLastError = true)]
    private static extern IntPtr SetupDiGetDeviceInterfaceDetail(
        IntPtr hDevInfo, ref SP_DEVICE_INTERFACE_DATA deviceInterfaceData,
        ref SP_DEVICE_INTERFACE_DETAIL_DATA deviceInterfaceDetailData,
        uint deviceInterfaceDetailDataSize, out uint requiredSize,
        ref SP_DEVINFO_DATA deviceInfoData);

    [DllImport("setupapi.dll", CharSet = CharSet.Auto, EntryPoint = "SetupDiGetDeviceInterfaceDetail", SetLastError = true)]
    private static extern IntPtr SetupDiGetDeviceInterfaceDetailSize(
        IntPtr hDevInfo, ref SP_DEVICE_INTERFACE_DATA deviceInterfaceData,
        IntPtr deviceInterfaceDetailData, uint deviceInterfaceDetailDataSize,
        out uint requiredSize, ref SP_DEVINFO_DATA deviceInfoData);

    [DllImport("setupapi.dll", SetLastError = true)]
    private static extern bool SetupDiDestroyDeviceInfoList(IntPtr deviceInfoSet);

    [StructLayout(LayoutKind.Sequential)]
    private struct SP_DEVICE_INTERFACE_DATA
    {
        public uint cbSize;
        public Guid InterfaceClassGuid;
        public uint Flags;
        public IntPtr Reserved;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
    private struct SP_DEVICE_INTERFACE_DETAIL_DATA
    {
        public uint cbSize;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 512)]
        public string DevicePath;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct SP_DEVINFO_DATA
    {
        public uint cbSize;
        public Guid ClassGuid;
        public uint DevInst;
        public IntPtr Reserved;
    }

    public static string GetDevicePath(ushort vendorId, ushort productId)
    {
        Guid hidGuid;
        HidD_GetHidGuid(out hidGuid);

        IntPtr hDevInfo = SetupDiGetClassDevs(
            ref hidGuid, null, IntPtr.Zero,
            DIGCF_DEVICEINTERFACE | DIGCF_PRESENT);
        if (hDevInfo == INVALID_HANDLE_VALUE)
            return null;

        try
        {
            var interfaceData = new SP_DEVICE_INTERFACE_DATA();
            interfaceData.cbSize = (uint)Marshal.SizeOf(interfaceData);

            var infoData = new SP_DEVINFO_DATA();
            infoData.cbSize = (uint)Marshal.SizeOf(infoData);

            string wanted = string.Format(
                "vid_{0:x4}&pid_{1:x4}", vendorId, productId);

            uint index = 0;
            while (SetupDiEnumDeviceInterfaces(
                hDevInfo, IntPtr.Zero, ref hidGuid, index, ref interfaceData))
            {
                uint requiredSize = 0;
                SetupDiGetDeviceInterfaceDetailSize(
                    hDevInfo, ref interfaceData, IntPtr.Zero, 0,
                    out requiredSize, ref infoData);

                var detail = new SP_DEVICE_INTERFACE_DETAIL_DATA();
                detail.cbSize = (uint)(IntPtr.Size == 8 ? 8 : 5);

                if (SetupDiGetDeviceInterfaceDetail(
                    hDevInfo, ref interfaceData, ref detail, requiredSize,
                    out requiredSize, ref infoData) != IntPtr.Zero)
                {
                    if (!string.IsNullOrEmpty(detail.DevicePath) &&
                        detail.DevicePath.ToLowerInvariant().Contains(wanted))
                    {
                        return detail.DevicePath;
                    }
                }
                index++;
            }
            return null;
        }
        finally
        {
            SetupDiDestroyDeviceInfoList(hDevInfo);
        }
    }

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Auto)]
    private static extern SafeFileHandle CreateFile(
        string lpFileName, uint dwDesiredAccess, uint dwShareMode,
        IntPtr lpSecurityAttributes, uint dwCreationDisposition,
        uint dwFlagsAndAttributes, IntPtr hTemplateFile);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool WriteFile(
        SafeFileHandle hFile, byte[] lpBuffer, uint nNumberOfBytesToWrite,
        out uint lpNumberOfBytesWritten, IntPtr lpOverlapped);

    public static int LastError { get; private set; }

    public static bool SendReport(string devicePath, byte reportId, byte[] reportData)
    {
        LastError = 0;

        using (SafeFileHandle handle = CreateFile(
            devicePath,
            0xC0000000, // GENERIC_READ | GENERIC_WRITE
            3,          // FILE_SHARE_READ | FILE_SHARE_WRITE
            IntPtr.Zero,
            3,          // OPEN_EXISTING
            0,
            IntPtr.Zero))
        {
            if (handle.IsInvalid)
            {
                LastError = Marshal.GetLastWin32Error();
                return false;
            }

            byte[] buffer = new byte[reportData.Length + 1];
            buffer[0] = reportId;
            Array.Copy(reportData, 0, buffer, 1, reportData.Length);

            uint written;
            if (!WriteFile(handle, buffer, (uint)buffer.Length, out written, IntPtr.Zero))
            {
                LastError = Marshal.GetLastWin32Error();
                return false;
            }

            return true;
        }
    }
}
'@

# Gigabyte's KVM switch command is VCP 0xE0, sub-command 0x69, then a 16-bit
# value: 0x0000 = USB-B upstream, 0x0001 = Type-C upstream.
$sideNormalized = $Side.ToLowerInvariant()
$kvmValue = if ($sideNormalized -in @('usb-b', 'b', '0')) { 0x00 } else { 0x01 }

# 192-byte Realtek HID payload (the report ID 0 is prepended by SendReport).
$report = New-Object byte[] 192

# Realtek HID header used by OSD Sidekick / gbmonctl.
$report[0] = 0x40
$report[1] = 0xC6
$report[6] = 0x20
$report[8] = 0x6E
$report[10] = 0x80

# DDC/CI VCP Set packet at payload offset 0x40. The firmware supplies the
# checksum; gbmonctl also sends it without one.
$packet = [byte[]](0x51, 0x85, 0x03, 0xE0, 0x69, 0x00, [byte]$kvmValue)
[Array]::Copy($packet, 0, $report, 0x40, $packet.Length)

$devicePath = [GigakvmHid]::GetDevicePath([uint16]$VendorId, [uint16]$ProductId)

if ([string]::IsNullOrEmpty($devicePath)) {
    $vid = '{0:X4}' -f $VendorId
    $pid = '{0:X4}' -f $ProductId
    Write-Host "Realtek HID device VID_$vid&PID_$pid was not found." -ForegroundColor Red
    Write-Host ""
    Write-Host "Connect the monitor's USB upstream (USB-B or Type-C) to this PC, then check:"
    Write-Host "  Get-PnpDevice -PresentOnly | Where-Object InstanceId -match 'VID_$vid' | Format-Table Status,Class,FriendlyName,InstanceId"
    Write-Host ""
    Write-Host "Look for a 'HID-compliant vendor-defined device' under Human Interface Devices."
    exit 1
}

$headerHex = ($report[0..15] | ForEach-Object { $_.ToString('X2') }) -join ' '
$packetHex = ($report[0x40..0x47] | ForEach-Object { $_.ToString('X2') }) -join ' '

Write-Host "HID device: $devicePath"
Write-Host "Header:     $headerHex"
Write-Host "Packet:     $packetHex"

if ($DryRun) {
    Write-Host "Dry run: report not sent."
    exit 0
}

$sent = [GigakvmHid]::SendReport($devicePath, [byte]0, $report)
if (-not $sent) {
    Write-Host "Failed to write the HID report (error $([GigakvmHid]::LastError))." -ForegroundColor Red
    exit 1
}

Write-Host "KVM switched to $Side." -ForegroundColor Green
