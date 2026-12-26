# Mirabox D69 USB-HID Protocol Documentation

Reverse-engineered directly from the live connected device and the bundled
`Miracraft/MiraBoxCraft/SDLibrary1.dll` + `MiraBox Craft.exe` binaries.

## Live Hardware Identification

| Field | Value |
|-------|-------|
| Vendor ID (`VID`) | `0x2100` |
| Product ID (`PID`) | `0x0027` |
| Release (`bcdDevice`) | `0x0002` |
| Usage Page | `0xFFA0` |
| Usage | `0x0001` |
| Interface | `0` |
| Manufacturer | `HOTSPOTEKUSB` |
| Product | `HOTSPOTEKUSB HID DEMO` |
| Serial (example) | `<device-serial>` |
| Native Display Resolution | `480 × 1280` (portrait; landscape UI is `1280 × 480`) |
| `InputReportByteLength` | `513` bytes (`1` byte Report ID + `512` bytes payload) |
| `OutputReportByteLength` | `1025` bytes (`1` byte Report ID `0x00` + `1024` bytes payload) |
| `FeatureReportByteLength` | `0` |

Because the device uses a standard USB HID interface, no kernel driver or
`MiraboxVDD` virtual display driver is required on either **Windows** or **macOS**.

## Packet Framing

Every HID output report written via `hid_write` is **1025 bytes**:

```text
Offset 0      : 0x00          (HID Report ID)
Offset 1..4   : "CRT"         (0x43, 0x52, 0x54)
Offset 4..6   : 0x00, 0x00    (reserved)
Offset 6..    : ASCII verb + binary parameters
Remaining     : zero-padded to 1025 bytes
```

## Verified Commands (`SDLibrary1.dll` & `MiraBox Craft.exe`)

| Command | Source Method | Payload Bytes (starting at offset 1, after `0x00` Report ID) |
|---------|---------------|----------------------------------------------------------------|
| **Wake / Display On** | `SDDevice::addWakeUpScreenPack` | `43 52 54 00 00 44 49 53 00 00 01` (`CRT\0\0DIS\0\0\x01`) |
| **Sleep / Screen Off** | `SDDevice::addScreenOffPack` | `43 52 54 00 00 48 41 4E 00 00 01` (`CRT\0\0HAN\0\0\x01`) |
| **Brightness (0..100)** | `SDDevice::addAdjustBrightnessPack` | `43 52 54 00 00 4C 49 47 00 00 <pct:u8>` (`CRT\0\0LIG\0\0<pct>`) |
| **Clear All** | `SDDevice::addClearAllCommand` | `43 52 54 00 00 43 4C 45 00 00 00 FF` (`CRT\0\0CLE\0\0\0\xFF`) |
| **Commit / Flush** | `SDDevice::addFinishCommand` | `43 52 54 00 00 53 54 50` (`CRT\0\0STP`) |
| **Heartbeat / Keepalive** | `SDDevice::addHeartbeatPack` | `43 52 54 00 00 43 4F 4E 4E 45 43 54` (`CRT\0\0CONNECT`) |
| **Draw Image (`DRA`)** | `SDDevice::getSecondaryScreenPicInfo` | 32-byte header prepended directly to JPEG bytes: `CRT\0\0DRA` + `<total_len:32-bit BE>` + `<id:u8>` + `<x:16-bit BE>` + `<y:16-bit BE>` + `<w:16-bit BE>` + `<h:16-bit BE>` + 11 zero bytes |
| **Mode Change (`MOD`)** | `SDDevice::addModeChangedCommand` | `43 52 54 00 00 4D 4F 44 00 00 <mode:u8>` (`CRT\0\0MOD\0\0<mode>`) |
| **Device Status (`SET`)** | `D69DeviceOperation::sendDeviceStatus` | `43 52 54 00 00 53 45 54 00 00 00 <status:u8>` (`CRT\0\0SET\0\0\0<status>`) |
| **Extended Screen Mode (`SCREEN`)** | `D69DeviceOperation::sendScreenCommandToDevice` | `43 52 54 00 00 53 43 52 45 45 4E <mode:u8>` (`CRT\0\0SCREEN\x01` = PC live frames, `\x00` = onboard clock) |
| **Software Reset (`INIT`)** | `D69DeviceOperation::sendSoftwareReset` | `43 52 54 00 00 49 4E 49 54 00 00` (`CRT\0\0INIT\0\0`) |
| **Batch Image Size (`BAT`)** | `SDDevice::sendPicSizeCommand` | `CRT\0\0BAT\0\0` + `<size:16-bit BE>` + `<id:u8>` |
| **Time Sync (`TIM`)** | `D69DeviceOperation::sendCurrentDateTime` | `CRT\0\0TIM` (header prefix observed in `MiraBox Craft.exe`) |
| **Onboard Clock (`UIB`/`UIR`/`UIC`)** | `D69DeviceOperation::updateBlueClock` | Begin (`UIB`), Resource (`UIR`), Commit (`UIC`) |

### `DRA` Secondary Screen Image Transfer

`SDDevice::getSecondaryScreenPicInfo` prepends a **32-byte header** directly in
front of the raw JPEG bytes (`QByteArray::prepend` at `SDLibrary1.dll` `0x036153`):

1. Build the 32-byte header:
   - `[0..3]`   = `CRT`
   - `[3..5]`   = `0x00, 0x00`
   - `[5..8]`   = `DRA`
   - `[8..12]`  = `jpeg_bytes.len() + 32` (32-bit big-endian, **includes the 32-byte header**)
   - `[12]`     = target/image ID (`0xB1` for D69 fullscreen frames, verified in `D69DeviceOperation::sendExtendedFrame` @ `0x23DBE4`)
   - `[13..15]` = `width` (16-bit big-endian, verified in `getSecondaryScreenPicInfo` @ `0x0296D4`)
   - `[15..17]` = `height` (16-bit big-endian, @ `0x02970D`)
   - `[17..19]` = `x` (16-bit big-endian, @ `0x029746`)
   - `[19..21]` = `y` (16-bit big-endian, @ `0x029780`)
   - `[21..32]` = `0x00` padding
2. Concatenate `[header(32) || jpeg_bytes]` and split the combined stream into
   **1024-byte** chunks. For each chunk, send a 1025-byte HID report with
   `[0] = 0x00` (Report ID), `[1..1+len] = chunk`, and zero padding.
3. Send the 1025-byte `STP` (`CRT\0\0STP`) commit packet.

## Reference Orientation

- `logoCrossD69.jpg` and `logoVerticalD69.jpg` in `CoreConfiguration` are both
  `480 × 1280`.
- When rendering a landscape dashboard (`1280 × 480`), `MiraLite` rotates it 90°
  clockwise (or configurable) to `480 × 1280` before JPEG encoding if hardware
  rotation is needed.
