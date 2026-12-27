use crate::config::AppConfig;
use crate::i18n::Language;
use crate::plugins::registry::{is_allowed_remote_url, DEFAULT_RAW_BASE_URL};
use anyhow::{bail, Context, Result};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::Duration;

pub const DEFAULT_THEMES_REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/julian-schulte/MiraLite-Plugins/main/themes.json";

const MAX_THEMES_JSON_BYTES: usize = 2 * 1024 * 1024;
const MAX_PREVIEW_IMG_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FrameStyle {
    #[default]
    ReticleHairline,
    SoftCard,
    DoubleBezel,
    BrutalistRule,
    RyzoneHex,
    LiquidChrome,
    MinimalFlat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BarStyle {
    #[default]
    Segmented,
    SmoothSolid,
    ThinRail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum IndicatorStyle {
    #[default]
    SquareLed,
    RoundDot,
    PillBar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClockFont {
    #[default]
    Mono,
    RyzoneDisplay,
    LiquidChrome,
    BoldMinimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeAnimation {
    #[default]
    None,
    RyzonePulse,
    LiquidSheen,
}

fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ThemeStyle {
    pub void_bg: [u8; 3],
    pub panel_bg: [u8; 4],
    pub grid_line: [u8; 3],
    pub tick_mark: [u8; 3],
    pub seg_off: [u8; 3],
    pub trace_bg: [u8; 3],
    pub text_primary: [u8; 3],
    pub text_secondary: [u8; 3],
    pub text_muted: [u8; 3],
    pub accent: [u8; 3],
    pub accent_secondary: [u8; 3],
    pub warning: [u8; 3],
    pub danger: [u8; 3],
    pub frame_style: FrameStyle,
    pub bar_style: BarStyle,
    pub indicator_style: IndicatorStyle,
    pub corner_radius: f32,
    pub cell_gap: f32,
    #[serde(default)]
    pub clock_font: ClockFont,
    #[serde(default)]
    pub body_bold: bool,
    #[serde(default = "default_one")]
    pub font_scale: f32,
    #[serde(default = "default_one")]
    pub padding_scale: f32,
    #[serde(default)]
    pub animation: ThemeAnimation,
}

impl Default for ThemeStyle {
    fn default() -> Self {
        Self::tech_noir()
    }
}

impl ThemeStyle {
    /// 1. Tech Noir — Precision obsidian OLED instrument with cold phosphor mint signal.
    pub fn tech_noir() -> Self {
        Self {
            void_bg: [6, 7, 9],
            panel_bg: [13, 15, 18, 224],
            grid_line: [31, 36, 44],
            tick_mark: [66, 76, 90],
            seg_off: [23, 27, 34],
            trace_bg: [10, 12, 15],
            text_primary: [242, 244, 247],
            text_secondary: [148, 158, 172],
            text_muted: [96, 106, 120],
            accent: [46, 230, 166],
            accent_secondary: [186, 212, 232],
            warning: [242, 169, 59],
            danger: [240, 72, 72],
            frame_style: FrameStyle::ReticleHairline,
            bar_style: BarStyle::Segmented,
            indicator_style: IndicatorStyle::SquareLed,
            corner_radius: 0.0,
            cell_gap: 0.0,
            clock_font: ClockFont::Mono,
            body_bold: false,
            font_scale: 1.0,
            padding_scale: 1.0,
            animation: ThemeAnimation::None,
        }
    }

    /// 2. Nordic Slate — Calm Scandinavian studio cards with low-glare frost cyan accents.
    pub fn nordic_slate() -> Self {
        Self {
            void_bg: [20, 24, 32],
            panel_bg: [30, 36, 48, 245],
            grid_line: [47, 56, 74],
            tick_mark: [76, 89, 114],
            seg_off: [40, 48, 64],
            trace_bg: [24, 29, 39],
            text_primary: [236, 239, 244],
            text_secondary: [158, 170, 190],
            text_muted: [110, 123, 146],
            accent: [136, 192, 208],
            accent_secondary: [129, 161, 193],
            warning: [235, 203, 139],
            danger: [191, 97, 106],
            frame_style: FrameStyle::SoftCard,
            bar_style: BarStyle::SmoothSolid,
            indicator_style: IndicatorStyle::RoundDot,
            corner_radius: 10.0,
            cell_gap: 8.0,
            clock_font: ClockFont::Mono,
            body_bold: false,
            font_scale: 1.0,
            padding_scale: 1.0,
            animation: ThemeAnimation::None,
        }
    }

    /// 3. Amber Cockpit — Zero-blue-light avionics telemetry in warm amber phosphor on matte charcoal.
    pub fn amber_cockpit() -> Self {
        Self {
            void_bg: [10, 8, 6],
            panel_bg: [20, 16, 12, 238],
            grid_line: [52, 39, 25],
            tick_mark: [128, 92, 46],
            seg_off: [34, 26, 18],
            trace_bg: [14, 11, 8],
            text_primary: [255, 243, 220],
            text_secondary: [198, 166, 124],
            text_muted: [134, 108, 76],
            accent: [255, 159, 28],
            accent_secondary: [255, 209, 102],
            warning: [255, 107, 53],
            danger: [230, 57, 70],
            frame_style: FrameStyle::DoubleBezel,
            bar_style: BarStyle::Segmented,
            indicator_style: IndicatorStyle::PillBar,
            corner_radius: 2.0,
            cell_gap: 4.0,
            clock_font: ClockFont::Mono,
            body_bold: false,
            font_scale: 1.0,
            padding_scale: 1.0,
            animation: ThemeAnimation::None,
        }
    }

    /// 4. Swiss Editorial — High-contrast daylight light theme inspired by Swiss typography & Braun clocks.
    pub fn swiss_editorial() -> Self {
        Self {
            void_bg: [243, 242, 238],
            panel_bg: [255, 255, 255, 250],
            grid_line: [206, 202, 192],
            tick_mark: [32, 32, 30],
            seg_off: [224, 221, 214],
            trace_bg: [246, 245, 241],
            text_primary: [20, 20, 19],
            text_secondary: [82, 80, 74],
            text_muted: [124, 120, 112],
            accent: [224, 68, 31],
            accent_secondary: [37, 99, 158],
            warning: [210, 125, 0],
            danger: [198, 36, 36],
            frame_style: FrameStyle::BrutalistRule,
            bar_style: BarStyle::ThinRail,
            indicator_style: IndicatorStyle::SquareLed,
            corner_radius: 0.0,
            cell_gap: 0.0,
            clock_font: ClockFont::Mono,
            body_bold: false,
            font_scale: 1.0,
            padding_scale: 1.0,
            animation: ThemeAnimation::None,
        }
    }

    /// 5. Cobalt Glass — Deep midnight sapphire HUD with crisp electric sky-cyan telemetry.
    pub fn cobalt_glass() -> Self {
        Self {
            void_bg: [7, 11, 20],
            panel_bg: [15, 23, 42, 242],
            grid_line: [32, 48, 78],
            tick_mark: [68, 104, 162],
            seg_off: [24, 36, 60],
            trace_bg: [10, 16, 30],
            text_primary: [241, 245, 249],
            text_secondary: [148, 163, 184],
            text_muted: [100, 116, 139],
            accent: [56, 189, 248],
            accent_secondary: [129, 140, 248],
            warning: [251, 191, 36],
            danger: [251, 113, 133],
            frame_style: FrameStyle::SoftCard,
            bar_style: BarStyle::SmoothSolid,
            indicator_style: IndicatorStyle::PillBar,
            corner_radius: 8.0,
            cell_gap: 6.0,
            clock_font: ClockFont::Mono,
            body_bold: false,
            font_scale: 1.0,
            padding_scale: 1.0,
            animation: ThemeAnimation::None,
        }
    }

    /// 6. RYZONE Original — Official Carbon Glassmorphism (#101110) + Neon Green (#00FE00) + animated GIF & neon pulse rails.
    pub fn ryzone_original() -> Self {
        Self {
            void_bg: [16, 17, 16],
            panel_bg: [20, 23, 20, 208],
            grid_line: [38, 62, 38],
            tick_mark: [0, 254, 0],
            seg_off: [26, 34, 26],
            trace_bg: [13, 17, 13],
            text_primary: [255, 255, 255],
            text_secondary: [196, 202, 196],
            text_muted: [143, 152, 143],
            accent: [0, 254, 0],
            accent_secondary: [134, 239, 172],
            warning: [250, 204, 21],
            danger: [248, 68, 68],
            frame_style: FrameStyle::RyzoneHex,
            bar_style: BarStyle::Segmented,
            indicator_style: IndicatorStyle::SquareLed,
            corner_radius: 6.0,
            cell_gap: 6.0,
            clock_font: ClockFont::RyzoneDisplay,
            body_bold: false,
            font_scale: 1.04,
            padding_scale: 0.94,
            animation: ThemeAnimation::RyzonePulse,
        }
    }

    /// 7. Liquid Metal — Sculpted dark titanium-mercury surfaces with animated chrome specular sheen & Audiowide clock font.
    pub fn liquid_metal() -> Self {
        Self {
            void_bg: [7, 9, 12],
            panel_bg: [24, 29, 37, 246],
            grid_line: [118, 132, 152],
            tick_mark: [216, 228, 242],
            seg_off: [34, 41, 52],
            trace_bg: [14, 18, 24],
            text_primary: [246, 249, 252],
            text_secondary: [188, 200, 216],
            text_muted: [128, 142, 162],
            accent: [165, 216, 255],
            accent_secondary: [216, 226, 238],
            warning: [245, 194, 107],
            danger: [244, 106, 122],
            frame_style: FrameStyle::LiquidChrome,
            bar_style: BarStyle::SmoothSolid,
            indicator_style: IndicatorStyle::PillBar,
            corner_radius: 12.0,
            cell_gap: 8.0,
            clock_font: ClockFont::LiquidChrome,
            body_bold: false,
            font_scale: 1.0,
            padding_scale: 0.96,
            animation: ThemeAnimation::LiquidSheen,
        }
    }

    /// 8. Bold Minimal — Ultra-legible large & chunky typography, minimal whitespace, pure zero-noise layout.
    pub fn bold_minimal() -> Self {
        Self {
            void_bg: [4, 4, 4],
            panel_bg: [8, 8, 8, 255],
            grid_line: [40, 40, 40],
            tick_mark: [72, 72, 72],
            seg_off: [28, 28, 28],
            trace_bg: [10, 10, 10],
            text_primary: [255, 255, 255],
            text_secondary: [212, 212, 212],
            text_muted: [146, 146, 146],
            accent: [255, 230, 0],
            accent_secondary: [0, 229, 255],
            warning: [255, 149, 0],
            danger: [255, 59, 48],
            frame_style: FrameStyle::MinimalFlat,
            bar_style: BarStyle::SmoothSolid,
            indicator_style: IndicatorStyle::SquareLed,
            corner_radius: 0.0,
            cell_gap: 0.0,
            clock_font: ClockFont::BoldMinimal,
            body_bold: true,
            font_scale: 1.22,
            padding_scale: 0.48,
            animation: ThemeAnimation::None,
        }
    }

    pub fn builtin_by_id(id: &str) -> Option<Self> {
        match id {
            "tech-noir" => Some(Self::tech_noir()),
            "ryzone-original" => Some(Self::ryzone_original()),
            "liquid-metal" => Some(Self::liquid_metal()),
            "bold-minimal" => Some(Self::bold_minimal()),
            "nordic-slate" => Some(Self::nordic_slate()),
            "amber-cockpit" => Some(Self::amber_cockpit()),
            "swiss-editorial" => Some(Self::swiss_editorial()),
            "cobalt-glass" => Some(Self::cobalt_glass()),
            _ => None,
        }
    }

    pub fn is_light(&self) -> bool {
        let luma = 0.2126 * self.void_bg[0] as f32
            + 0.7152 * self.void_bg[1] as f32
            + 0.0722 * self.void_bg[2] as f32;
        luma > 130.0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ThemeLocaleOverride {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub i18n: HashMap<String, ThemeLocaleOverride>,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub theme_file: String,
    #[serde(default)]
    pub background_gif: Option<String>,
    #[serde(default)]
    pub style: ThemeStyle,
}

impl ThemeEntry {
    pub fn display_name(&self, lang: Language) -> &str {
        if lang == Language::De {
            if let Some(n) = self.i18n.get("de").and_then(|o| o.name.as_deref()) {
                if !n.trim().is_empty() {
                    return n;
                }
            }
        }
        &self.name
    }

    pub fn display_desc(&self, lang: Language) -> &str {
        if lang == Language::De {
            if let Some(d) = self.i18n.get("de").and_then(|o| o.description.as_deref()) {
                if !d.trim().is_empty() {
                    return d;
                }
            }
        }
        &self.description
    }

    pub fn resolve_asset_url(&self, raw_base: &str, rel_path: &str) -> String {
        let trimmed = rel_path.trim();
        if trimmed.is_empty() || trimmed.contains("..") || trimmed.contains('\\') {
            return String::new();
        }
        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            return if is_allowed_remote_url(trimmed) {
                trimmed.to_string()
            } else {
                String::new()
            };
        }
        let base = if is_allowed_remote_url(raw_base.trim()) {
            raw_base.trim()
        } else {
            DEFAULT_RAW_BASE_URL
        };
        format!(
            "{}/{}",
            base.trim_end_matches('/'),
            trimmed.trim_start_matches('/')
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeRegistry {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub repository: String,
    #[serde(default = "default_raw_base")]
    pub raw_base_url: String,
    #[serde(default)]
    pub themes: Vec<ThemeEntry>,
}

fn default_schema_version() -> u32 {
    1
}

fn default_raw_base() -> String {
    DEFAULT_RAW_BASE_URL.to_string()
}

pub fn validate_theme_id(id: &str) -> Result<()> {
    if id.is_empty() || id.len() > 64 {
        bail!("Invalid theme id length");
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        bail!("Invalid characters in theme id '{id}'");
    }
    Ok(())
}

pub fn themes_root_dir() -> PathBuf {
    AppConfig::config_dir().join("themes")
}

pub fn theme_install_dir(theme_id: &str) -> Result<PathBuf> {
    validate_theme_id(theme_id)?;
    Ok(themes_root_dir().join(theme_id))
}

pub fn theme_background_path(theme_id: &str) -> Option<PathBuf> {
    let dir = theme_install_dir(theme_id).ok()?;
    let gif = dir.join("background.gif");
    if gif.is_file() {
        Some(gif)
    } else {
        None
    }
}

pub fn scan_installed_themes() -> HashSet<String> {
    let mut set = HashSet::new();
    set.insert("tech-noir".to_string());
    let root = themes_root_dir();
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("theme.json").is_file() {
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    if validate_theme_id(name).is_ok() {
                        set.insert(name.to_string());
                    }
                }
            }
        }
    }
    set
}

/// Resolves the active `ThemeStyle` for `AppConfig`:
/// 1) cached inline style on `AppConfig` if matching,
/// 2) locally installed `themes/<id>/theme.json`,
/// 3) built-in fallback style by ID,
/// 4) `ThemeStyle::tech_noir()`.
pub fn resolve_active_style(cfg: &AppConfig) -> ThemeStyle {
    if let Some(ref inline) = cfg.theme_style {
        return inline.clone();
    }
    if let Ok(dir) = theme_install_dir(&cfg.active_theme_id) {
        if let Ok(raw) = fs::read_to_string(dir.join("theme.json")) {
            if let Ok(entry) = serde_json::from_str::<ThemeEntry>(&raw) {
                return entry.style;
            }
            if let Ok(style) = serde_json::from_str::<ThemeStyle>(&raw) {
                return style;
            }
        }
    }
    ThemeStyle::builtin_by_id(&cfg.active_theme_id).unwrap_or_else(ThemeStyle::tech_noir)
}

pub enum ThemeEvent {
    CatalogLoaded(Result<ThemeRegistry, String>),
    PreviewLoaded {
        url: String,
        result: Result<RgbaImage, String>,
    },
    InstallFinished {
        theme_id: String,
        result: Result<ThemeStyle, String>,
    },
}

pub struct ThemeLibraryStore {
    rt: tokio::runtime::Handle,
    client: reqwest::Client,
    tx: mpsc::Sender<ThemeEvent>,
    rx: mpsc::Receiver<ThemeEvent>,
    pub registry: Option<Arc<ThemeRegistry>>,
    pub loading_catalog: bool,
    pub catalog_error: Option<String>,
    pub installed_ids: HashSet<String>,
    pub installing_ids: HashSet<String>,
    pub status_notice: Option<(String, bool)>,
    requested_previews: HashSet<String>,
    pub failed_previews: HashSet<String>,
    pub loaded_previews: HashMap<String, RgbaImage>,
}

impl ThemeLibraryStore {
    pub fn new(rt: tokio::runtime::Handle) -> Self {
        let client = reqwest::Client::builder()
            .user_agent("MiraLite/0.1")
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let (tx, rx) = mpsc::channel();
        let installed_ids = scan_installed_themes();
        let cached = load_cached_themes().or_else(|| Some(default_offline_theme_registry()));

        let mut store = Self {
            rt,
            client,
            tx,
            rx,
            registry: cached.map(Arc::new),
            loading_catalog: false,
            catalog_error: None,
            installed_ids,
            installing_ids: HashSet::new(),
            status_notice: None,
            requested_previews: HashSet::new(),
            failed_previews: HashSet::new(),
            loaded_previews: HashMap::new(),
        };
        store.refresh_catalog();
        store
    }

    pub fn refresh_catalog(&mut self) {
        if self.loading_catalog {
            return;
        }
        self.loading_catalog = true;
        self.catalog_error = None;
        self.installed_ids = scan_installed_themes();
        let client = self.client.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = fetch_themes_registry(&client, DEFAULT_THEMES_REGISTRY_URL).await;
            if let Ok(ref reg) = res {
                let _ = save_cached_themes(reg);
            }
            let _ = tx.send(ThemeEvent::CatalogLoaded(res.map_err(|e| e.to_string())));
        });
    }

    pub fn ensure_preview_requested(&mut self, url: &str) {
        if url.is_empty()
            || self.loaded_previews.contains_key(url)
            || self.requested_previews.contains(url)
        {
            return;
        }
        self.requested_previews.insert(url.to_string());
        self.failed_previews.remove(url);
        let client = self.client.clone();
        let tx = self.tx.clone();
        let url_owned = url.to_string();
        self.rt.spawn(async move {
            let res = fetch_preview_image(&client, &url_owned).await;
            let _ = tx.send(ThemeEvent::PreviewLoaded {
                url: url_owned,
                result: res.map_err(|e| e.to_string()),
            });
        });
    }

    pub fn download_and_install(&mut self, entry: ThemeEntry, raw_base: String) {
        if self.installing_ids.contains(&entry.id) {
            return;
        }
        self.installing_ids.insert(entry.id.clone());
        let client = self.client.clone();
        let tx = self.tx.clone();
        let theme_id = entry.id.clone();
        self.rt.spawn(async move {
            let res = download_theme_package(&client, &entry, &raw_base).await;
            let _ = tx.send(ThemeEvent::InstallFinished {
                theme_id,
                result: res.map_err(|e| e.to_string()),
            });
        });
    }

    pub fn uninstall_theme(&mut self, theme_id: &str) -> Result<()> {
        if theme_id == "tech-noir" {
            bail!("Default theme cannot be removed");
        }
        let dir = theme_install_dir(theme_id)?;
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        self.installed_ids.remove(theme_id);
        Ok(())
    }

    /// Drains pending background results. Returns `(theme_id, ThemeStyle)` for newly installed themes.
    pub fn poll_events(&mut self) -> Vec<(String, ThemeStyle)> {
        let mut installed = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                ThemeEvent::CatalogLoaded(res) => {
                    self.loading_catalog = false;
                    match res {
                        Ok(reg) => {
                            self.registry = Some(Arc::new(reg));
                            self.catalog_error = None;
                        }
                        Err(err) => {
                            self.catalog_error = Some(err);
                        }
                    }
                }
                ThemeEvent::PreviewLoaded { url, result } => match result {
                    Ok(img) => {
                        self.loaded_previews.insert(url, img);
                    }
                    Err(_) => {
                        self.failed_previews.insert(url);
                    }
                },
                ThemeEvent::InstallFinished { theme_id, result } => {
                    self.installing_ids.remove(&theme_id);
                    match result {
                        Ok(style) => {
                            self.installed_ids.insert(theme_id.clone());
                            installed.push((theme_id, style));
                        }
                        Err(err) => {
                            self.status_notice = Some((err, false));
                        }
                    }
                }
            }
        }
        installed
    }
}

pub fn default_offline_theme_registry() -> ThemeRegistry {
    ThemeRegistry {
        schema_version: 1,
        repository: "https://github.com/julian-schulte/MiraLite-Plugins".to_string(),
        raw_base_url: DEFAULT_RAW_BASE_URL.to_string(),
        themes: vec![
            ThemeEntry {
                id: "tech-noir".to_string(),
                name: "Tech Noir".to_string(),
                author: "MiraLite".to_string(),
                version: "1.0.0".to_string(),
                mode: "dark".to_string(),
                description: "Obsidian OLED instrument aesthetic with 1px corner reticles, segmented LED meters and cold phosphor mint telemetry.".to_string(),
                i18n: HashMap::from([(
                    "de".to_string(),
                    ThemeLocaleOverride {
                        name: Some("Tech Noir".to_string()),
                        description: Some("Obsidian-OLED-Instrumenten-Look mit 1px-Haarlinien, Eckmarken, segmentierten LED-Balken und Phosphor-Mint-Akzent.".to_string()),
                    },
                )]),
                preview: "themes/tech-noir/preview.png".to_string(),
                theme_file: "themes/tech-noir/theme.json".to_string(),
                background_gif: None,
                style: ThemeStyle::tech_noir(),
            },
            ThemeEntry {
                id: "ryzone-original".to_string(),
                name: "RYZONE Original".to_string(),
                author: "RYZONE".to_string(),
                version: "1.0.0".to_string(),
                mode: "dark".to_string(),
                description: "Official RYZONE Carbon Glassmorphism with #00FE00 Neon Green, animated hexagon GIF backdrop, traveling neon pulses and bold geometric clock.".to_string(),
                i18n: HashMap::from([(
                    "de".to_string(),
                    ThemeLocaleOverride {
                        name: Some("RYZONE Original".to_string()),
                        description: Some("Originales RYZONE Carbon-Glassmorphismus-Theme in #00FE00 Neon-Grün mit animiertem Hexagon-GIF, Neon-Lauflichtern und markanter Uhr.".to_string()),
                    },
                )]),
                preview: "themes/ryzone-original/preview.png".to_string(),
                theme_file: "themes/ryzone-original/theme.json".to_string(),
                background_gif: Some("themes/ryzone-original/background.gif".to_string()),
                style: ThemeStyle::ryzone_original(),
            },
            ThemeEntry {
                id: "liquid-metal".to_string(),
                name: "Liquid Metal".to_string(),
                author: "MiraLite".to_string(),
                version: "1.0.0".to_string(),
                mode: "dark".to_string(),
                description: "Sculpted dark titanium-mercury surfaces with animated diagonal chrome sheen, metallic rim bevels and futuristic Audiowide clock font.".to_string(),
                i18n: HashMap::from([(
                    "de".to_string(),
                    ThemeLocaleOverride {
                        name: Some("Liquid Metal".to_string()),
                        description: Some("Gebürstetes Flüssigmetall-Design mit animiertem Chrom-Lichtreflex, metallischen Kanten und futuristischer Audiowide-Uhrschrift.".to_string()),
                    },
                )]),
                preview: "themes/liquid-metal/preview.png".to_string(),
                theme_file: "themes/liquid-metal/theme.json".to_string(),
                background_gif: None,
                style: ThemeStyle::liquid_metal(),
            },
            ThemeEntry {
                id: "bold-minimal".to_string(),
                name: "Bold Minimal".to_string(),
                author: "MiraLite".to_string(),
                version: "1.0.0".to_string(),
                mode: "dark".to_string(),
                description: "Maximum-legibility minimalist layout with oversized chunky Archivo Black typography, tight whitespace and 20:1 pure white contrast.".to_string(),
                i18n: HashMap::from([(
                    "de".to_string(),
                    ThemeLocaleOverride {
                        name: Some("Bold Minimal (Extra Lesbar)".to_string()),
                        description: Some("Extra gut lesbares, minimalistisches Layout mit großer, fetter Archivo-Black-Schrift, wenig Weißraum und maximalem Kontrast.".to_string()),
                    },
                )]),
                preview: "themes/bold-minimal/preview.png".to_string(),
                theme_file: "themes/bold-minimal/theme.json".to_string(),
                background_gif: None,
                style: ThemeStyle::bold_minimal(),
            },
            ThemeEntry {
                id: "nordic-slate".to_string(),
                name: "Nordic Slate".to_string(),
                author: "MiraLite".to_string(),
                version: "1.0.0".to_string(),
                mode: "dark".to_string(),
                description: "Calm Scandinavian slate cards with rounded geometry, smooth progress bars and frost-cyan accents for all-day focus.".to_string(),
                i18n: HashMap::from([(
                    "de".to_string(),
                    ThemeLocaleOverride {
                        name: Some("Nordic Slate".to_string()),
                        description: Some("Ruhige skandinavische Schiefer-Karten mit abgerundeten Ecken, glatten Balken und Frost-Cyan für entspanntes Arbeiten.".to_string()),
                    },
                )]),
                preview: "themes/nordic-slate/preview.png".to_string(),
                theme_file: "themes/nordic-slate/theme.json".to_string(),
                background_gif: None,
                style: ThemeStyle::nordic_slate(),
            },
            ThemeEntry {
                id: "amber-cockpit".to_string(),
                name: "Amber Cockpit".to_string(),
                author: "MiraLite".to_string(),
                version: "1.0.0".to_string(),
                mode: "dark".to_string(),
                description: "Zero-blue-light avionics telemetry in warm amber phosphor on matte charcoal with machined double bezels.".to_string(),
                i18n: HashMap::from([(
                    "de".to_string(),
                    ThemeLocaleOverride {
                        name: Some("Amber Cockpit".to_string()),
                        description: Some("Blaulichtfreie Avionik-Telemetrie in warmem Bernstein-Phosphor auf mattem Anthrazit mit Doppelrahmen.".to_string()),
                    },
                )]),
                preview: "themes/amber-cockpit/preview.png".to_string(),
                theme_file: "themes/amber-cockpit/theme.json".to_string(),
                background_gif: None,
                style: ThemeStyle::amber_cockpit(),
            },
            ThemeEntry {
                id: "swiss-editorial".to_string(),
                name: "Swiss Editorial".to_string(),
                author: "MiraLite".to_string(),
                version: "1.0.0".to_string(),
                mode: "light".to_string(),
                description: "High-contrast daylight theme inspired by Swiss typography and Braun desk clocks — warm paper, deep ink and vermilion rails.".to_string(),
                i18n: HashMap::from([(
                    "de".to_string(),
                    ThemeLocaleOverride {
                        name: Some("Swiss Editorial (Hell)".to_string()),
                        description: Some("Kontrastreiches Tageslicht-Theme inspiriert von Schweizer Typografie & Braun-Uhren — warmes Papier, tiefe Tinte und Zinnoberrot.".to_string()),
                    },
                )]),
                preview: "themes/swiss-editorial/preview.png".to_string(),
                theme_file: "themes/swiss-editorial/theme.json".to_string(),
                background_gif: None,
                style: ThemeStyle::swiss_editorial(),
            },
            ThemeEntry {
                id: "cobalt-glass".to_string(),
                name: "Cobalt Glass".to_string(),
                author: "MiraLite".to_string(),
                version: "1.0.0".to_string(),
                mode: "dark".to_string(),
                description: "Deep midnight sapphire aerospace HUD with floating slate-blue cards, pill indicators and electric sky-cyan readouts.".to_string(),
                i18n: HashMap::from([(
                    "de".to_string(),
                    ThemeLocaleOverride {
                        name: Some("Cobalt Glass".to_string()),
                        description: Some("Tiefes Mitternachts-Saphir-HUD mit schwebenden blauen Karten, Pill-Indikatoren und elektrischem Cyan.".to_string()),
                    },
                )]),
                preview: "themes/cobalt-glass/preview.png".to_string(),
                theme_file: "themes/cobalt-glass/theme.json".to_string(),
                background_gif: None,
                style: ThemeStyle::cobalt_glass(),
            },
        ],
    }
}

fn cache_file_path() -> PathBuf {
    themes_root_dir().join("themes_cache.json")
}

fn load_cached_themes() -> Option<ThemeRegistry> {
    let raw = fs::read_to_string(cache_file_path()).ok()?;
    serde_json::from_str(&raw).ok()
}

fn save_cached_themes(reg: &ThemeRegistry) -> Result<()> {
    let path = cache_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, serde_json::to_string_pretty(reg)?)?;
    Ok(())
}

async fn fetch_bounded(client: &reqwest::Client, url: &str, max_bytes: usize) -> Result<Vec<u8>> {
    if !is_allowed_remote_url(url) {
        bail!("Blocked untrusted URL: {url}");
    }
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        bail!("HTTP {} fetching {url}", resp.status());
    }
    if let Some(len) = resp.content_length() {
        if len as usize > max_bytes {
            bail!("Response too large ({len} bytes)");
        }
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > max_bytes {
        bail!("Response exceeded max size ({} bytes)", bytes.len());
    }
    Ok(bytes.to_vec())
}

async fn fetch_themes_registry(client: &reqwest::Client, url: &str) -> Result<ThemeRegistry> {
    let bytes = fetch_bounded(client, url, MAX_THEMES_JSON_BYTES).await?;
    let reg: ThemeRegistry =
        serde_json::from_slice(&bytes).context("Failed to parse themes.json")?;
    Ok(reg)
}

async fn fetch_preview_image(client: &reqwest::Client, url: &str) -> Result<RgbaImage> {
    let bytes = fetch_bounded(client, url, MAX_PREVIEW_IMG_BYTES).await?;
    let dyn_img = image::load_from_memory(&bytes)?;
    Ok(dyn_img.to_rgba8())
}

async fn download_theme_package(
    client: &reqwest::Client,
    entry: &ThemeEntry,
    raw_base: &str,
) -> Result<ThemeStyle> {
    let dir = theme_install_dir(&entry.id)?;
    fs::create_dir_all(&dir)?;

    let mut final_entry = entry.clone();
    if !entry.theme_file.is_empty() {
        let url = entry.resolve_asset_url(raw_base, &entry.theme_file);
        if let Ok(bytes) = fetch_bounded(client, &url, MAX_THEMES_JSON_BYTES).await {
            if let Ok(remote_entry) = serde_json::from_slice::<ThemeEntry>(&bytes) {
                final_entry = remote_entry;
            }
        }
    }

    if let Some(bg_rel) = final_entry.background_gif.as_deref() {
        let bg_url = final_entry.resolve_asset_url(raw_base, bg_rel);
        if let Ok(bytes) = fetch_bounded(client, &bg_url, MAX_PREVIEW_IMG_BYTES).await {
            let _ = fs::write(dir.join("background.gif"), &bytes);
        }
    }

    fs::write(
        dir.join("theme.json"),
        serde_json::to_string_pretty(&final_entry)?,
    )?;
    Ok(final_entry.style)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curated_themes_serialize_and_have_unique_ids() {
        let reg = default_offline_theme_registry();
        assert_eq!(reg.themes.len(), 8);
        let mut ids = HashSet::new();
        for t in &reg.themes {
            assert!(validate_theme_id(&t.id).is_ok());
            assert!(ids.insert(t.id.clone()));
            let json = serde_json::to_string(t).expect("serialize");
            let back: ThemeEntry = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(back.style, t.style);
        }
        assert!(ThemeStyle::swiss_editorial().is_light());
        assert!(!ThemeStyle::tech_noir().is_light());
        assert!(validate_theme_id("../evil").is_err());
    }
}
