use crate::i18n::{self, Language};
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
pub struct DeviceConfig {
    /// Optional hex/decimal Vendor ID override. Defaults to auto-detect (0x2100).
    pub vid: Option<u16>,
    /// Optional hex/decimal Product ID override. Defaults to auto-detect (0x0027).
    pub pid: Option<u16>,
    /// Backlight brightness in percent (0..=100).
    pub brightness: u8,
    /// Dashboard layout orientation.
    pub orientation: Orientation,
    /// Target frames per second pushed to the D69 (1..=10).
    pub fps: u8,
    /// Whether the panel backlight should be awake.
    pub screen_on: bool,
    /// Rotate landscape frames 90 deg CW to match the native 480x1280 panel.
    pub rotate_landscape_for_hardware: bool,
    /// JPEG compression quality (1..=95).
    pub jpeg_quality: u8,
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self {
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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppConfig {
    #[serde(default)]
    pub general: GeneralConfig,
    pub device: DeviceConfig,
    pub background: BackgroundConfig,
    pub widgets: WidgetsConfig,
    pub weather: WeatherConfig,
    pub bambulab: BambuConfig,
    #[serde(default)]
    pub dashboard: DashboardConfig,
    #[serde(default)]
    pub wow: WowConfig,
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        if let Some(dirs) = ProjectDirs::from("de", "miralite", "miralite") {
            dirs.config_dir().join("config.toml")
        } else {
            PathBuf::from("miralite.toml")
        }
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(content) = fs::read_to_string(&path) {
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

    pub fn save(&self) -> Result<()> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create config dir {}", parent.display()))?;
        }
        let encoded = toml::to_string_pretty(self).context("Failed to serialize config")?;
        fs::write(&path, encoded)
            .with_context(|| format!("Failed to write config {}", path.display()))?;
        Ok(())
    }

    pub fn sanitize(&mut self) {
        self.device.brightness = self.device.brightness.min(100);
        self.device.fps = self.device.fps.clamp(1, 10);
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
    }
}
