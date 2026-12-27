# Contributing to MiraLite

Welcome! Whether you're contributing manually or working alongside an AI coding assistant, please follow these rules so parallel collaboration stays fast, safe, and conflict-free.

---

## 1. First-Time Setup

1. Clone the repository into a fresh folder:
   ```powershell
   git clone https://github.com/julian-schulte/MiraLite.git
   cd MiraLite
   ```
2. **Protect your privacy (Public Repo):** Enable **"Keep my email addresses private"** in GitHub *Settings → Emails*, then configure your GitHub noreply address locally:
   ```powershell
   git config user.name "<your-github-username>"
   git config user.email "<id>+<username>@users.noreply.github.com"
   ```

---

## 2. Branch & Pull Request Rules

- **Never commit or push directly to `main`.** Always start from the latest `main` and create a dedicated feature or fix branch:
  ```powershell
  git checkout main
  git pull origin main
  git checkout -b feat/short-topic-name   # or fix/short-topic-name
  ```
- **Never force-push (`git push --force`)** or rewrite shared history.
- Push changes to your feature branch (`git push -u origin <branch>`) and open a **Pull Request (PR)** into `main`.
- Keep PRs small and focused. Avoid editing `src/ui.rs` in parallel across multiple active branches—coordinate UI vs. backend/hardware work first.

---

## 3. Privacy & Security (Public Repository!)

Before every commit, verify your diff (`git diff`) contains **zero personal or secret data**:

- No personal local paths (`C:\Users\...`, `D:\BattleNet\...`, etc.)
- No private emails, account names, or character/realm secrets
- No Bambu Lab LAN IPs, printer serial numbers, or LAN Access Codes
- No API keys, tokens, or local config files (`%APPDATA%\miralite\`, `target/` are excluded from Git)

---

## 4. Architecture, Design & Protocol Rules

- **D69SE USB-HID Protocol (`src/device/`, [PROTOCOL.md](PROTOCOL.md)):**
  - Keep JPEG encoding strictly **Baseline `4:2:0`** (`jpeg-encoder` `SamplingFactor::F_2_2`).
  - Keep the 32-byte `DRA` header order `(width, height, x, y)` with `target_id = 0xB1` and the 5-second `CONNECT` keepalive heartbeat intact.
- **Localization (`locales/en.json` & `locales/de.json`):**
  - Every user-facing string in the Desktop UI, D69 canvas, and tray menu must be added to **both** `locales/en.json` (short, punchy English originals) and `locales/de.json` (German) with identical keys and `{{placeholder}}` names.
- **Tech Noir Visual Language:**
  - Keep the obsidian-carbon palette (`#090A0C` canvas, `#121418` surface, `#20242B` 1px hairlines, Cold Phosphor Mint `#2EE6A6` accent), bundled fonts (*Space Grotesk* + *JetBrains Mono*), and custom vector painter icons (no raw Unicode emoji icons).
- **Widget Plugins & Themes:**
  - New downloadable widgets, icons, screenshot galleries, and display themes belong in the public [**MiraLite-Plugins**](https://github.com/julian-schulte/MiraLite-Plugins) registry repository.
  - AI coding assistants creating custom themes should load the bundled [`miralite-theme-creator`](https://github.com/julian-schulte/MiraLite-Plugins/tree/main/skills/miralite-theme-creator) skill (includes schema rules, D69 OLED contrast constraints, and `scripts/validate_theme.py`).

---

## 5. Required Checks Before Pushing

Run tests and verify the build compiles cleanly before every commit:

```powershell
# Stop any running instance on Windows before linking
Stop-Process -Name miralite -Force -ErrorAction SilentlyContinue

cargo test
cargo build
```

All unit tests (including `i18n` key/placeholder parity, grid editor, profiles, and plugin registry security checks) must pass before opening a PR.

### Testing Without / With Hardware
- **Without a D69 display:** Enable **Settings → Developer Options → Demo mode**, or export PNG previews via `.\target\debug\miralite.exe --render-preview .\preview_out`.
- **With a connected D69SE:** Run `.\target\debug\miralite.exe --probe` and `.\target\debug\miralite.exe --test-frame` to verify live hardware output.
