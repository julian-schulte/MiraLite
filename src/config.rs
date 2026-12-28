use crate::device::display::{DisplayModel, DisplayResolutionPreset};
use crate::i18n::{self, Language};
use crate::themes::ThemeStyle;
use anyhow::{Context, Result};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    #[default]
    Landscape,
    Portrait,
}

impl Orientation {
    pub fn canvas_size(self) -> (u32, u32) {
        match self {
            Orientation::Landscape => (1280, 480),
            Orientation::Portrait => (480, 1280),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceConfig {
    /// Active target display model (Mirabox D69, Turing 3.5"/8.8", HDMI Window, or Browser/Tablet).
    pub model: DisplayModel,
    /// Resolution preset used by HDMI/Monitor Window and Browser/Tablet displays.
    pub resolution_preset: DisplayResolutionPreset,
    /// Optional serial port override for Turing USB-Serial displays (empty = auto-detect).
    pub serial_port: String,
    /// Port for the local Browser/Tablet live display HTTP/MJPEG stream.
    pub web_port: u16,
    /// Allow LAN devices (tablets/phones on local Wi-Fi) to connect to the web stream.
    pub web_allow_lan: bool,
    /// Open borderless HDMI / secondary monitor display window.
    pub monitor_window_open: bool,
    /// Render borderless HDMI / secondary monitor window in fullscreen.
    pub monitor_fullscreen: bool,
    /// Keep HDMI / secondary monitor window always on top.
    pub monitor_always_on_top: bool,
    /// Initial window position `[x, y]` for the HDMI / secondary monitor window.
    pub monitor_pos: [f32; 2],
    /// Optional hex/decimal Vendor ID override. Defaults to auto-detect (0x2100).
    pub vid: Option<u16>,
    /// Optional hex/decimal Product ID override. Defaults to auto-detect (0x0027).
    pub pid: Option<u16>,
    /// Backlight brightness in percent (0..=100).
    pub brightness: u8,
    /// Dashboard layout orientation.
    pub orientation: Orientation,
    /// Target frames per second pushed to the display (1..=10).
    pub fps: u8,
    /// Whether the panel backlight should be awake.
    pub screen_on: bool,
    /// Rotate landscape frames 90 deg CW to match native portrait panels (D69 / Turing 8.8").
    pub rotate_landscape_for_hardware: bool,
    /// JPEG compression quality (1..=95).
    pub jpeg_quality: u8,
}

impl DeviceConfig {
    pub fn canvas_size(&self) -> (u32, u32) {
        self.model.canvas_size(self.orientation, self.resolution_preset)
    }
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self {
            model: DisplayModel::MiraboxD69,
            resolution_preset: DisplayResolutionPreset::Hd1280x720,
            serial_port: String::new(),
            web_port: 4690,
            web_allow_lan: false,
            monitor_window_open: false,
            monitor_fullscreen: false,
            monitor_always_on_top: false,
            monitor_pos: [120.0, 120.0],
            vid: None,
            pid: None,
            brightness: 80,
            orientation: Orientation::Landscape,
            fps: 1,
            screen_on: true,
            rotate_landscape_for_hardware: true,
            jpeg_quality: 82,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackgroundConfig {
    /// Optional path to a PNG, JPG, or animated GIF background.
    pub image_path: Option<PathBuf>,
    /// Dark overlay opacity on top of the background image (0.0..=0.95).
    pub dim_opacity: f32,
}

impl Default for BackgroundConfig {
    fn default() -> Self {
        Self {
            image_path: None,
            dim_opacity: 0.55,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WidgetsConfig {
    pub clock: bool,
    pub sysmon: bool,
    pub weather: bool,
    pub media: bool,
    pub bambulab: bool,
}

impl Default for WidgetsConfig {
    fn default() -> Self {
        Self {
            clock: true,
            sysmon: true,
            weather: true,
            media: true,
            bambulab: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeatherConfig {
    pub city: String,
    pub latitude: f64,
    pub longitude: f64,
    pub refresh_minutes: u64,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self {
            city: "Berlin".to_string(),
            latitude: 52.52,
            longitude: 13.405,
            refresh_minutes: 15,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BambuConfig {
    pub enabled: bool,
    pub printer_name: String,
    pub ip: String,
    pub serial: String,
    pub access_code: String,
}

impl Default for BambuConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            printer_name: "Bambu Lab X2D".to_string(),
            ip: String::new(),
            serial: String::new(),
            access_code: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    /// UI and display language (`en` default, `de` German).
    pub language: Language,
    /// Launch MiraLite automatically on OS login.
    pub autostart: bool,
    /// Start hidden in the system tray (used with autostart / `--minimized`).
    pub start_minimized: bool,
    /// Closing the window (`X`) hides to system tray instead of exiting.
    pub close_to_tray: bool,
    /// Minimizing the window (`_`) hides to system tray instead of the taskbar.
    pub minimize_to_tray: bool,
    /// Show realistic sample telemetry in the preview (useful without hardware).
    pub demo_mode: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            language: Language::En,
            autostart: false,
            start_minimized: true,
            close_to_tray: true,
            minimize_to_tray: false,
            demo_mode: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WowConfig {
    pub enabled: bool,
    pub saved_variables_path: String,
    pub pixel_bridge_enabled: bool,
}

impl Default for WowConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            saved_variables_path: String::new(),
            pixel_bridge_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DashboardView {
    #[default]
    Overview,
    BigClock,
    BigSysmon,
    BigBambu,
    BigMedia,
    BigWow,
}

impl DashboardView {
    pub const ALL: [DashboardView; 6] = [
        DashboardView::Overview,
        DashboardView::BigClock,
        DashboardView::BigSysmon,
        DashboardView::BigBambu,
        DashboardView::BigMedia,
        DashboardView::BigWow,
    ];

    pub fn label(self, lang: Language) -> String {
        let key = match self {
            DashboardView::Overview => "views.overview",
            DashboardView::BigClock => "views.big_clock",
            DashboardView::BigSysmon => "views.big_sysmon",
            DashboardView::BigBambu => "views.big_bambu",
            DashboardView::BigMedia => "views.big_media",
            DashboardView::BigWow => "views.big_wow",
        };
        i18n::t(lang, key)
    }

    /// Returns whether this view is available given optional plugin toggles.
    pub fn is_available(self, cfg: &AppConfig) -> bool {
        match self {
            DashboardView::BigBambu => cfg.bambulab.enabled,
            DashboardView::BigWow => cfg.wow.enabled,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardConfig {
    pub active_view: DashboardView,
    pub carousel_enabled: bool,
    pub carousel_interval_secs: u64,
    pub carousel_views: Vec<DashboardView>,
}

impl Default for DashboardConfig {
    fn default() -> Self {
        Self {
            active_view: DashboardView::Overview,
            carousel_enabled: false,
            carousel_interval_secs: 10,
            carousel_views: vec![
                DashboardView::Overview,
                DashboardView::BigClock,
                DashboardView::BigSysmon,
                DashboardView::BigBambu,
                DashboardView::BigWow,
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ImageFit {
    #[default]
    Cover,
    Contain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetKind {
    Clock,
    Weather,
    Sysmon,
    Media,
    Image,
    BambuLab,
    Wow,
}

impl WidgetKind {
    pub const ALL: [WidgetKind; 7] = [
        WidgetKind::Clock,
        WidgetKind::Weather,
        WidgetKind::Sysmon,
        WidgetKind::Media,
        WidgetKind::Image,
        WidgetKind::BambuLab,
        WidgetKind::Wow,
    ];

    pub fn label(self, lang: Language) -> String {
        let key = match self {
            WidgetKind::Clock => "editor.widgets.clock",
            WidgetKind::Weather => "editor.widgets.weather",
            WidgetKind::Sysmon => "editor.widgets.sysmon",
            WidgetKind::Media => "editor.widgets.media",
            WidgetKind::Image => "editor.widgets.image",
            WidgetKind::BambuLab => "editor.widgets.bambulab",
            WidgetKind::Wow => "editor.widgets.wow",
        };
        i18n::t(lang, key)
    }

    pub fn description(self, lang: Language) -> String {
        let key = match self {
            WidgetKind::Clock => "widgets.clock_desc",
            WidgetKind::Weather => "widgets.weather_desc",
            WidgetKind::Sysmon => "widgets.sysmon_desc",
            WidgetKind::Media => "widgets.media_desc",
            WidgetKind::Image => "editor.widgets.image_desc",
            WidgetKind::BambuLab => "settings.bambu_desc",
            WidgetKind::Wow => "settings.wow_desc",
        };
        i18n::t(lang, key)
    }

    pub fn plugin_id(self) -> &'static str {
        match self {
            WidgetKind::Clock => "clock-date",
            WidgetKind::Weather => "weather-openmeteo",
            WidgetKind::Sysmon => "sysmon-telemetry",
            WidgetKind::Media => "now-playing",
            WidgetKind::Image => "image-gif",
            WidgetKind::BambuLab => "bambu-lab",
            WidgetKind::Wow => "wow-forever",
        }
    }

    pub fn min_size(self, orientation: Orientation) -> (u8, u8) {
        match orientation {
            Orientation::Landscape => match self {
                WidgetKind::Clock => (3, 1),
                WidgetKind::Weather => (3, 1),
                WidgetKind::Sysmon => (3, 2),
                WidgetKind::Media => (3, 1),
                WidgetKind::Image => (2, 1),
                WidgetKind::BambuLab => (4, 2),
                WidgetKind::Wow => (4, 2),
            },
            Orientation::Portrait => match self {
                WidgetKind::Clock => (2, 2),
                WidgetKind::Weather => (2, 1),
                WidgetKind::Sysmon => (2, 3),
                WidgetKind::Media => (2, 1),
                WidgetKind::Image => (2, 2),
                WidgetKind::BambuLab => (2, 3),
                WidgetKind::Wow => (2, 3),
            },
        }
    }

    pub fn default_size(self, orientation: Orientation) -> (u8, u8) {
        match orientation {
            Orientation::Landscape => match self {
                WidgetKind::Clock => (4, 2),
                WidgetKind::Weather => (4, 1),
                WidgetKind::Sysmon => (4, 3),
                WidgetKind::Media => (6, 1),
                WidgetKind::Image => (4, 2),
                WidgetKind::BambuLab => (4, 3),
                WidgetKind::Wow => (4, 3),
            },
            Orientation::Portrait => match self {
                WidgetKind::Clock => (4, 2),
                WidgetKind::Weather => (4, 1),
                WidgetKind::Sysmon => (4, 4),
                WidgetKind::Media => (4, 1),
                WidgetKind::Image => (4, 3),
                WidgetKind::BambuLab => (4, 4),
                WidgetKind::Wow => (4, 4),
            },
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WidgetInstance {
    pub id: u64,
    pub kind: WidgetKind,
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
    #[serde(default = "default_true")]
    pub show_seconds: bool,
    #[serde(default = "default_true")]
    pub show_trace: bool,
    pub compact: bool,
    pub image_path: Option<PathBuf>,
    pub image_fit: ImageFit,
}

impl Default for WidgetInstance {
    fn default() -> Self {
        Self::new(1, WidgetKind::Clock, 0, 0, 4, 2)
    }
}

impl WidgetInstance {
    pub fn new(id: u64, kind: WidgetKind, x: u8, y: u8, w: u8, h: u8) -> Self {
        Self {
            id,
            kind,
            x,
            y,
            w,
            h,
            show_seconds: true,
            show_trace: true,
            compact: false,
            image_path: None,
            image_fit: ImageFit::Cover,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltinPage {
    Overview,
    ClockWeather,
    Sysmon,
    BambuLab,
    Media,
    Wow,
}

impl BuiltinPage {
    pub fn label(self, lang: Language) -> String {
        let key = match self {
            BuiltinPage::Overview => "views.overview",
            BuiltinPage::ClockWeather => "views.big_clock",
            BuiltinPage::Sysmon => "views.big_sysmon",
            BuiltinPage::BambuLab => "views.big_bambu",
            BuiltinPage::Media => "views.big_media",
            BuiltinPage::Wow => "views.big_wow",
        };
        i18n::t(lang, key)
    }

    pub fn is_available(self, cfg: &AppConfig) -> bool {
        match self {
            BuiltinPage::BambuLab => cfg.bambulab.enabled,
            BuiltinPage::Wow => cfg.wow.enabled,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DashboardPage {
    pub id: u64,
    pub name: String,
    pub builtin: Option<BuiltinPage>,
    #[serde(default = "default_true")]
    pub in_carousel: bool,
    pub landscape_widgets: Vec<WidgetInstance>,
    pub portrait_widgets: Vec<WidgetInstance>,
}

impl Default for DashboardPage {
    fn default() -> Self {
        crate::editor::prebuilt_page(1, BuiltinPage::Overview, false)
    }
}

impl DashboardPage {
    pub fn display_name(&self, lang: Language) -> String {
        if let Some(b) = self.builtin {
            b.label(lang)
        } else if self.name.trim().is_empty() {
            i18n::t(lang, "pages.untitled")
        } else {
            self.name.clone()
        }
    }

    pub fn is_available(&self, cfg: &AppConfig) -> bool {
        match self.builtin {
            Some(b) => b.is_available(cfg),
            None => true,
        }
    }

    pub fn widgets_for(&self, orientation: Orientation) -> &[WidgetInstance] {
        match orientation {
            Orientation::Landscape => &self.landscape_widgets,
            Orientation::Portrait => &self.portrait_widgets,
        }
    }

    pub fn widgets_for_mut(&mut self, orientation: Orientation) -> &mut Vec<WidgetInstance> {
        match orientation {
            Orientation::Landscape => &mut self.landscape_widgets,
            Orientation::Portrait => &mut self.portrait_widgets,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorConfig {
    pub pages: Vec<DashboardPage>,
    pub active_page_id: u64,
    // Legacy fields preserved for smooth migration of older config.toml files
    #[serde(default, skip_serializing)]
    pub landscape_widgets: Vec<WidgetInstance>,
    #[serde(default, skip_serializing)]
    pub portrait_widgets: Vec<WidgetInstance>,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            pages: crate::editor::default_pages(false),
            active_page_id: 1,
            landscape_widgets: Vec::new(),
            portrait_widgets: Vec::new(),
        }
    }
}

impl EditorConfig {
    pub fn ensure_pages(&mut self, include_bambu: bool) {
        if self.pages.is_empty() {
            self.pages = crate::editor::default_pages(include_bambu);
            if !self.landscape_widgets.is_empty() {
                if let Some(ov) = self.pages.first_mut() {
                    ov.landscape_widgets = std::mem::take(&mut self.landscape_widgets);
                }
            }
            if !self.portrait_widgets.is_empty() {
                if let Some(ov) = self.pages.first_mut() {
                    ov.portrait_widgets = std::mem::take(&mut self.portrait_widgets);
                }
            }
            self.active_page_id = self.pages[0].id;
        }
    }

    pub fn page_by_id(&self, id: u64) -> Option<&DashboardPage> {
        self.pages.iter().find(|p| p.id == id)
    }

    pub fn page_by_id_mut(&mut self, id: u64) -> Option<&mut DashboardPage> {
        self.pages.iter_mut().find(|p| p.id == id)
    }

    pub fn active_page(&self) -> &DashboardPage {
        self.page_by_id(self.active_page_id)
            .unwrap_or(&self.pages[0])
    }

    pub fn active_page_mut(&mut self) -> &mut DashboardPage {
        let active_id = self.active_page_id;
        if let Some(idx) = self.pages.iter().position(|p| p.id == active_id) {
            &mut self.pages[idx]
        } else {
            &mut self.pages[0]
        }
    }

    pub fn next_page_id(&self) -> u64 {
        self.pages.iter().map(|p| p.id).max().unwrap_or(0) + 1
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub device: DeviceConfig,
    pub background: BackgroundConfig,
    pub widgets: WidgetsConfig,
    pub weather: WeatherConfig,
    pub bambulab: BambuConfig,
    pub dashboard: DashboardConfig,
    pub wow: WowConfig,
    pub editor: EditorConfig,
    pub installed_plugins: Vec<String>,
    pub plugins_initialized: bool,
    #[serde(default = "default_theme_id")]
    pub active_theme_id: String,
    #[serde(default)]
    pub theme_style: Option<ThemeStyle>,
}

fn default_theme_id() -> String {
    "tech-noir".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut cfg = Self {
            general: GeneralConfig::default(),
            device: DeviceConfig::default(),
            background: BackgroundConfig::default(),
            widgets: WidgetsConfig::default(),
            weather: WeatherConfig::default(),
            bambulab: BambuConfig::default(),
            dashboard: DashboardConfig::default(),
            wow: WowConfig::default(),
            editor: EditorConfig::default(),
            installed_plugins: Self::default_core_plugin_ids(),
            plugins_initialized: true,
            active_theme_id: default_theme_id(),
            theme_style: None,
        };
        cfg.sanitize();
        cfg
    }
}

impl AppConfig {
    pub fn default_core_plugin_ids() -> Vec<String> {
        vec![
            "clock-date".to_string(),
            "weather-openmeteo".to_string(),
            "sysmon-telemetry".to_string(),
            "now-playing".to_string(),
            "image-gif".to_string(),
        ]
    }

    pub fn config_dir() -> PathBuf {
        if let Some(dirs) = ProjectDirs::from("de", "miralite", "miralite") {
            dirs.config_dir().to_path_buf()
        } else {
            PathBuf::from(".")
        }
    }

    pub fn config_path() -> PathBuf {
        Self::config_dir().join("config.toml")
    }

    pub fn load_from(path: &std::path::Path) -> Self {
        if let Ok(content) = fs::read_to_string(path) {
            match toml::from_str::<AppConfig>(&content) {
                Ok(mut cfg) => {
                    cfg.sanitize();
                    return cfg;
                }
                Err(err) => {
                    tracing::warn!("Failed to parse {}: {err}; using defaults", path.display());
                }
            }
        }
        Self::default()
    }

    pub fn save_to(&self, path: &std::path::Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create config dir {}", parent.display()))?;
        }
        let encoded = toml::to_string_pretty(self).context("Failed to serialize config")?;
        fs::write(path, encoded)
            .with_context(|| format!("Failed to write config {}", path.display()))?;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn load() -> Self {
        Self::load_from(&Self::config_path())
    }

    #[allow(dead_code)]
    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::config_path())
    }

    pub fn is_plugin_installed(&self, plugin_id: &str) -> bool {
        self.installed_plugins.iter().any(|p| p == plugin_id)
    }

    pub fn is_widget_kind_installed(&self, kind: WidgetKind) -> bool {
        self.is_plugin_installed(kind.plugin_id())
    }

    pub fn mark_plugin_installed(&mut self, plugin_id: &str, kind: Option<WidgetKind>) {
        if !self.installed_plugins.iter().any(|p| p == plugin_id) {
            self.installed_plugins.push(plugin_id.to_string());
        }
        self.plugins_initialized = true;
        match kind {
            Some(WidgetKind::Clock) => self.widgets.clock = true,
            Some(WidgetKind::Weather) => self.widgets.weather = true,
            Some(WidgetKind::Sysmon) => self.widgets.sysmon = true,
            Some(WidgetKind::Media) => self.widgets.media = true,
            Some(WidgetKind::BambuLab) => self.bambulab.enabled = true,
            Some(WidgetKind::Wow) => self.wow.enabled = true,
            _ => {}
        }
    }

    pub fn mark_plugin_uninstalled(&mut self, plugin_id: &str, kind: Option<WidgetKind>) {
        self.installed_plugins.retain(|p| p != plugin_id);
        self.plugins_initialized = true;
        match kind {
            Some(WidgetKind::Clock) => self.widgets.clock = false,
            Some(WidgetKind::Weather) => self.widgets.weather = false,
            Some(WidgetKind::Sysmon) => self.widgets.sysmon = false,
            Some(WidgetKind::Media) => self.widgets.media = false,
            Some(WidgetKind::BambuLab) => self.bambulab.enabled = false,
            Some(WidgetKind::Wow) => self.wow.enabled = false,
            _ => {}
        }
    }

    pub fn sanitize(&mut self) {
        if !self.plugins_initialized {
            self.installed_plugins = Self::default_core_plugin_ids();
            if self.bambulab.enabled {
                self.installed_plugins.push("bambu-lab".to_string());
            }
            if self.wow.enabled {
                self.installed_plugins.push("wow-forever".to_string());
            }
            self.plugins_initialized = true;
        }
        self.device.brightness = self.device.brightness.min(100);
        let max_fps = self.device.model.profile().max_fps;
        self.device.fps = self.device.fps.clamp(1, max_fps);
        self.device.jpeg_quality = self.device.jpeg_quality.clamp(30, 95);
        self.background.dim_opacity = self.background.dim_opacity.clamp(0.0, 0.95);
        self.weather.refresh_minutes = self.weather.refresh_minutes.max(5);
        self.dashboard.carousel_interval_secs = self.dashboard.carousel_interval_secs.clamp(3, 300);
        if self.dashboard.carousel_views.is_empty() {
            self.dashboard.carousel_views.push(DashboardView::Overview);
        }
        if !self.dashboard.active_view.is_available(self) {
            self.dashboard.active_view = DashboardView::Overview;
        }
        self.editor.ensure_pages(self.bambulab.enabled);
        let active_ok = self
            .editor
            .page_by_id(self.editor.active_page_id)
            .map_or(false, |p| p.is_available(self));
        if !active_ok {
            self.editor.active_page_id = self.editor.pages[0].id;
        }
    }
}
