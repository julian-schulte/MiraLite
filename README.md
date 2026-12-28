# MiraLite

**The ultra-lightweight, native Rust Desk Display Controller for Mirabox D69 / D69SE, Turing Smart Screen (3.5" & 8.8"), HDMI mini-monitors, and Browser / Tablet displays.**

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
| Live Preview | Requires hardware | Works **with or without** hardware (+ Demo Mode, HDMI window & Web stream) |

---

## Features

- **Multi-Display Architecture** — Switch target displays per profile from the top bar or Display panel: **Mirabox D69 / D69SE** (USB-HID), **Turing Smart Screen 3.5" & 8.8"** (USB-Serial RGB565), **HDMI / Secondary Monitor** (native borderless display window with drag-to-move & fullscreen), and **Browser / Tablet** (local MJPEG live stream with opt-in LAN access).
- **Display Themes & Public Theme Registry** — Switch the visual style of all display widgets per profile from the **Themes** tab (colors, frame geometry, progress bars, indicators, typography, and density) while keeping every layout and widget intact. Ships **8 curated UI/UX themes** via [**MiraLite-Plugins**](https://github.com/julian-schulte/MiraLite-Plugins) (**Tech Noir**, **RYZONE Original**, **Liquid Metal**, **Bold Minimal**, **Nordic Slate**, **Amber Cockpit**, **Swiss Editorial**, **Cobalt Glass**) plus the [`miralite-theme-creator`](https://agytmpl.ryzone.de/skills/miralite-theme-creator) AI skill for authoring custom themes.
- **Widget Library & Public Plugin Registry** — Browse, search, filter, inspect (icon, short & full description, interactive screenshot gallery), install, and uninstall widgets directly from the public [**MiraLite-Plugins**](https://github.com/julian-schulte/MiraLite-Plugins) repository with offline caching, HTTPS allowlist verification, and size-bounded downloads.
- **Profiles (Accounts)** — Save independent settings, installed widgets, and custom dashboards per profile and switch in one click from the bottom-left profile dock. Customize each profile with its own name, **16 geometric vector icons**, background color, and icon color.
- **Interactive Live-Preview Grid Editor** — Smartphone-homescreen-style drag & drop editor directly on the live display preview (`12×4` landscape / `4×12` portrait) with edge & corner resize handles, collision detection, `Ctrl+Z` undo, and a context-switching right sidebar (installed Widget Library with mini-previews ↔ live Widget Settings inspector).
- **Prebuilt & Custom Pages + Carousel** — 6 editable prebuilt pages (*Overview*, *Clock & Weather*, *System*, *Bambu Lab*, *Media*, *WoW*) plus unlimited custom pages (`+ New Page`, inline rename, reset/delete, and per-page carousel selection).
- **Image / GIF Widget** — Drop static photos (`PNG`/`JPG`/`WebP`/`BMP`) or animated `GIF`s into any grid cell with *Cover* or *Contain* scaling.
- **Tech Noir Hardware Design** — High-contrast obsidian OLED aesthetic with 1px hairline grids, bundled open-source fonts (*Space Grotesk* + *JetBrains Mono* for jitter-free tabular numerals), segmented LED/LCD meters, and a live CPU oscilloscope trace.
- **Direct USB-HID Protocol** (`VID 0x2100`, `PID 0x0027`) — Reverse-engineered `DRA` 4:2:0 JPEG streaming, brightness control, wake/sleep, automatic 90° rotation, and 5 s keepalive heartbeat (see [PROTOCOL.md](PROTOCOL.md)).
- **Clean Desktop Controller & Settings Menu** — Streamlined left sidebar (*Display & Preview*, *Widget Library*, *Themes*, and bottom-docked *Settings* + *Profile Switcher*), debounced auto-save, live OS **Autostart** (Windows Registry / macOS LaunchAgent), **Start minimized in tray** (`--minimized`), **Close-to-tray** & **Minimize-to-tray**, plus **Developer Options → Demo Mode** for hardware-free previewing.
- **Multilingual (`i18next`-compatible JSON)** — Crisp English defaults (`locales/en.json`) and complete German translation (`locales/de.json`) with live switching across the desktop UI, display canvas, and system tray menu.
- **Custom Backgrounds & Animated GIFs** — PNG, JPG, WebP, BMP, and animated GIFs with cover-fit scaling and adjustable dim overlay.
- **Core Widgets** — Local clock & date, free Open-Meteo weather (no API key), CPU/RAM/network + optional NVIDIA GPU (`nvidia-smi`), and Now Playing media (Windows SMTC / macOS Spotify & Music).
- **Optional Plugins (toggleable in Settings):**
  - **Bambu Lab X2D / H2D LAN-MQTT** — Direct local TLS (`mqtts://<ip>:8883`), dual-extruder temps, bed & chamber temps, AMS active tray, print progress, layers, and ETA.
  - **World of Warcraft Bridge *(Experimental)*** — Included ToS-safe Lua addon (`wow_addon/MiraD69Bridge`) using `SavedVariables` + an experimental top-left 36-block live pixel bridge.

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

# Launch directly hidden in the system tray (used by OS Autostart)
.\target\release\miralite.exe --minimized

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

### CLI Diagnostics & Tools
- `--probe` — List all USB-HID devices and highlight the Mirabox D69.
- `--test-frame` — Send a sample rendered dashboard frame (`DRA + STP`) and hold keepalive for 5 s.
- `--test-frame --mv` — Alternative `M_V` framing test.
- `--diag` — Full init handshake, brightness blink test, and hex dump of the first packet.
- `--probe-modes` — Cycle through 5 protocol modes for debugging firmware variants.
- `--test-logo <path.jpg>` — Send a raw `480×1280` 4:2:0 JPEG directly to the panel.
- `--render-preview <dir>` — Render demo PNG previews of all dashboard views (landscape & portrait) into `<dir>`.
- `--render-theme-previews <dir>` — Render `1280×480` demo PNG previews of all built-in display themes into `<dir>`.
- `--minimized` — Start hidden in the system tray.
- `--headless` — Run the display controller without a desktop window.

---

## Localization (`locales/`)

Translations use standard `i18next`-compatible nested JSON with `{{placeholder}}` interpolation:

- `locales/en.json` — English (default / fallback)
- `locales/de.json` — German

Automated unit tests (`cargo test`) enforce 100% key and placeholder parity across locale files.

---

## Configuration & Profiles

Profiles, per-profile settings/dashboards, and downloaded plugin packages auto-save locally on your machine (never committed to Git):

- **Windows:** `%APPDATA%\miralite\profiles.json`, `profiles\<id>.toml`, `plugins\<id>\`, `themes\<id>\`
- **macOS:** `~/Library/Application Support/miralite/profiles.json`, `profiles/<id>.toml`, `plugins/<id>/`, `themes/<id>/`

---

## Hardware Protocol & Contributing

- The reverse-engineered USB-HID command set (`CRT\0\0DIS`, `LIG`, `CONNECT`, `DRA`, `STP`, etc.) and 4:2:0 JPEG requirements are documented in [PROTOCOL.md](PROTOCOL.md).
- Collaboration rules, branching workflow, privacy guidelines, and AI-agent rules are documented in [CONTRIBUTING.md](CONTRIBUTING.md).

---

## License

- **MiraLite:** MIT License — see `Cargo.toml` for details.
- **Bundled Fonts:** *Space Grotesk*, *JetBrains Mono*, *Teko*, *Inter*, *Audiowide*, and *Archivo Black* under the SIL Open Font License 1.1 (`assets/fonts/OFL-*.txt`).
