# MiraLite

**The ultra-lightweight, native Rust replacement for `MiraBox Craft` on the Mirabox D69 / D69SE USB-HID desk display (`480×1280` / `1280×480`).**

> **~12 MB native binary** instead of ~1.5 GB of Chromium / QtWebEngine bloat.  
> No Electron. No Node.js. No virtual display driver (`MiraboxVDD`). No cloud account or telemetry.

---

## Why MiraLite?

| | MiraBox Craft (Original) | **MiraLite** |
|---|---|---|
| Footprint | ~1,500 MB (QtWebEngine / Chromium) | **~12 MB** single native binary |
| Driver | Custom virtual display driver (`MiraboxVDD`) | **Driverless** standard USB-HID (`hidapi`) |
| Platforms | Windows | **Windows & macOS** |
| Privacy | Cloud & bundled runtimes | **100% local** (only optional Open-Meteo weather) |
| Live Preview | Requires hardware | Works **with or without** a connected D69 |

---

## Features

- **Direct USB-HID Protocol** (`VID 0x2100`, `PID 0x0027`) — reverse-engineered `DRA` 4:2:0 JPEG streaming, brightness control, wake/sleep, automatic 90° rotation, and 5 s keepalive heartbeat (see [PROTOCOL.md](PROTOCOL.md)).
- **6 Dashboard Views & Carousel Mode** — *Overview*, *Big Clock & Weather*, *Big System Monitor*, *Big Bambu Lab*, *Big Media*, and *Big WoW* in both Landscape (`1280×480`) and Portrait (`480×1280`) with automatic or manual rotation.
- **Custom Backgrounds & Animated GIFs** — PNG, JPG, WebP, BMP, and animated GIFs with cover-fit scaling and adjustable dim overlay.
- **System Monitor** — CPU usage & temperature, RAM, network up/down throughput, and optional NVIDIA GPU metrics (`nvidia-smi`).
- **Clock & Weather** — Local clock/date plus free Open-Meteo weather (no API key required).
- **Now Playing Media** — Windows SMTC and macOS Spotify / Apple Music integration.
- **Bambu Lab X2D / H2D LAN-MQTT** — Direct local TLS connection (`mqtts://<ip>:8883`), dual-extruder temperatures, bed & chamber temps, AMS active tray, print progress, layers, and remaining time.
- **System Tray & Headless Mode** — Close-to-tray keeps the D69 running silently in the background, or run completely headless via `--headless`.
- **World of Warcraft Bridge *(Experimental)*** — Included ToS-safe Lua addon (`wow_addon/MiraD69Bridge`) using `SavedVariables` + an experimental top-left live pixel bridge (work in progress).

---

## Quick Start

### Prerequisites
- [Rust toolchain](https://rustup.rs/) (`cargo` & `rustc`)
- **macOS:** Xcode Command Line Tools (`xcode-select --install`) — uses native `IOKit.framework`, no extra drivers needed.

### Build & Run

#### Windows (PowerShell)
```powershell
cargo build --release

# Inspect connected HID devices and verify the D69 is detected
.\target\release\miralite.exe --probe

# Push a single test dashboard frame to the display
.\target\release\miralite.exe --test-frame

# Launch the desktop app with live preview & system tray
.\target\release\miralite.exe

# Run without GUI (background service only)
.\target\release\miralite.exe --headless
```

#### macOS
```bash
cargo build --release

./target/release/miralite --probe
./target/release/miralite --test-frame
./target/release/miralite
```

### CLI Diagnostics
- `--probe` — List all USB-HID devices and highlight the Mirabox D69.
- `--test-frame` — Send a sample rendered dashboard frame (`DRA + STP`) and hold keepalive for 5 s.
- `--test-frame --mv` — Alternative `M_V` framing test.
- `--diag` — Full init handshake, brightness blink test, and hex dump of the first packet.
- `--probe-modes` — Cycle through 5 protocol modes for debugging firmware variants.
- `--test-logo <path.jpg>` — Send a raw `480×1280` 4:2:0 JPEG directly to the panel.

---

## Configuration

Settings are saved locally on your machine (never committed to Git):

- **Windows:** `%APPDATA%\miralite\config.toml`
- **macOS:** `~/Library/Application Support/miralite/config.toml`

---

## Hardware Protocol

The reverse-engineered USB-HID command set (`CRT\0\0DIS`, `LIG`, `CONNECT`, `DRA`, `STP`, etc.) and 4:2:0 JPEG requirements are documented in [PROTOCOL.md](PROTOCOL.md).

---

## License

MIT License — see `Cargo.toml` for details.
