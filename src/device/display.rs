//! Unified display profiles, resolution presets, and backend trait for multi-display support.

use crate::config::{AppConfig, Orientation};
use crate::device::DeviceSummary;
use crate::i18n::{self, Language};
use crate::renderer::DashboardRenderer;
use anyhow::Result;
use image::RgbaImage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DisplayModel {
    #[default]
    MiraboxD69,
    Turing35,
    Turing88,
    MonitorWindow,
    WebDisplay,
}

impl DisplayModel {
    pub const ALL: [DisplayModel; 5] = [
        DisplayModel::MiraboxD69,
        DisplayModel::Turing35,
        DisplayModel::Turing88,
        DisplayModel::MonitorWindow,
        DisplayModel::WebDisplay,
    ];

    pub fn profile(self) -> DisplayProfile {
        match self {
            DisplayModel::MiraboxD69 => DisplayProfile {
                model: self,
                short_name: "D69 / D69SE",
                transport: "USB-HID",
                default_landscape: (1280, 480),
                max_fps: 10,
                supports_brightness: true,
                supports_sleep: true,
                supports_serial_port: false,
                supports_resolution_preset: false,
            },
            DisplayModel::Turing35 => DisplayProfile {
                model: self,
                short_name: "Turing 3.5\"",
                transport: "USB-Serial",
                default_landscape: (480, 320),
                max_fps: 10,
                supports_brightness: true,
                supports_sleep: true,
                supports_serial_port: true,
                supports_resolution_preset: false,
            },
            DisplayModel::Turing88 => DisplayProfile {
                model: self,
                short_name: "Turing 8.8\"",
                transport: "USB-Serial",
                default_landscape: (1920, 480),
                max_fps: 10,
                supports_brightness: true,
                supports_sleep: true,
                supports_serial_port: true,
                supports_resolution_preset: false,
            },
            DisplayModel::MonitorWindow => DisplayProfile {
                model: self,
                short_name: "HDMI / Monitor",
                transport: "Display Window",
                default_landscape: (1280, 720),
                max_fps: 60,
                supports_brightness: false,
                supports_sleep: false,
                supports_serial_port: false,
                supports_resolution_preset: true,
            },
            DisplayModel::WebDisplay => DisplayProfile {
                model: self,
                short_name: "Browser / Tablet",
                transport: "HTTP / MJPEG",
                default_landscape: (1280, 720),
                max_fps: 30,
                supports_brightness: false,
                supports_sleep: false,
                supports_serial_port: false,
                supports_resolution_preset: true,
            },
        }
    }

    pub fn label(self, lang: Language) -> String {
        let key = match self {
            DisplayModel::MiraboxD69 => "displays.model_d69",
            DisplayModel::Turing35 => "displays.model_turing35",
            DisplayModel::Turing88 => "displays.model_turing88",
            DisplayModel::MonitorWindow => "displays.model_monitor",
            DisplayModel::WebDisplay => "displays.model_web",
        };
        i18n::t(lang, key)
    }

    pub fn description(self, lang: Language) -> String {
        let key = match self {
            DisplayModel::MiraboxD69 => "displays.desc_d69",
            DisplayModel::Turing35 => "displays.desc_turing35",
            DisplayModel::Turing88 => "displays.desc_turing88",
            DisplayModel::MonitorWindow => "displays.desc_monitor",
            DisplayModel::WebDisplay => "displays.desc_web",
        };
        i18n::t(lang, key)
    }

    pub fn canvas_size(self, orientation: Orientation, preset: DisplayResolutionPreset) -> (u32, u32) {
        let prof = self.profile();
        let (lw, lh) = if prof.supports_resolution_preset {
            preset.landscape_size()
        } else {
            prof.default_landscape
        };
        match orientation {
            Orientation::Landscape => (lw, lh),
            Orientation::Portrait => (lh, lw),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DisplayResolutionPreset {
    Panel800x480,
    Bar1280x480,
    Ultrawide1920x480,
    #[default]
    Hd1280x720,
    Fhd1920x1080,
    Qhd2560x1440,
    Uhd3840x2160,
}

impl DisplayResolutionPreset {
    pub const ALL: [DisplayResolutionPreset; 7] = [
        DisplayResolutionPreset::Panel800x480,
        DisplayResolutionPreset::Bar1280x480,
        DisplayResolutionPreset::Ultrawide1920x480,
        DisplayResolutionPreset::Hd1280x720,
        DisplayResolutionPreset::Fhd1920x1080,
        DisplayResolutionPreset::Qhd2560x1440,
        DisplayResolutionPreset::Uhd3840x2160,
    ];

    pub fn landscape_size(self) -> (u32, u32) {
        match self {
            DisplayResolutionPreset::Panel800x480 => (800, 480),
            DisplayResolutionPreset::Bar1280x480 => (1280, 480),
            DisplayResolutionPreset::Ultrawide1920x480 => (1920, 480),
            DisplayResolutionPreset::Hd1280x720 => (1280, 720),
            DisplayResolutionPreset::Fhd1920x1080 => (1920, 1080),
            DisplayResolutionPreset::Qhd2560x1440 => (2560, 1440),
            DisplayResolutionPreset::Uhd3840x2160 => (3840, 2160),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DisplayResolutionPreset::Panel800x480 => "800 × 480 (5\" / 7\" HDMI)",
            DisplayResolutionPreset::Bar1280x480 => "1280 × 480 (D69 Bar)",
            DisplayResolutionPreset::Ultrawide1920x480 => "1920 × 480 (8.8\" Ultrawide)",
            DisplayResolutionPreset::Hd1280x720 => "1280 × 720 (720p HD)",
            DisplayResolutionPreset::Fhd1920x1080 => "1920 × 1080 (1080p Full HD)",
            DisplayResolutionPreset::Qhd2560x1440 => "2560 × 1440 (1440p QHD)",
            DisplayResolutionPreset::Uhd3840x2160 => "3840 × 2160 (4K UHD)",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DisplayProfile {
    #[allow(dead_code)]
    pub model: DisplayModel,
    pub short_name: &'static str,
    pub transport: &'static str,
    pub default_landscape: (u32, u32),
    pub max_fps: u8,
    pub supports_brightness: bool,
    pub supports_sleep: bool,
    pub supports_serial_port: bool,
    pub supports_resolution_preset: bool,
}

/// Common trait implemented by hardware display drivers (Mirabox D69 USB-HID, Turing Serial, etc.).
pub trait DisplayBackend: Send {
    fn summary(&self) -> &DeviceSummary;
    fn wake(&mut self) -> Result<()>;
    fn sleep(&mut self) -> Result<()>;
    fn set_brightness(&mut self, pct: u8) -> Result<()>;
    fn heartbeat_if_due(&mut self) -> Result<()>;
    fn send_frame(
        &mut self,
        canvas: &RgbaImage,
        cfg: &AppConfig,
        renderer: &DashboardRenderer,
    ) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_models_report_valid_canvas_sizes_for_both_orientations() {
        for model in DisplayModel::ALL {
            let (lw, lh) = model.canvas_size(Orientation::Landscape, DisplayResolutionPreset::Hd1280x720);
            let (pw, ph) = model.canvas_size(Orientation::Portrait, DisplayResolutionPreset::Hd1280x720);
            assert!(lw > lh, "{model:?} landscape should be wider than tall");
            assert_eq!((pw, ph), (lh, lw));
        }
        assert_eq!(
            DisplayModel::MiraboxD69.canvas_size(Orientation::Landscape, DisplayResolutionPreset::Hd1280x720),
            (1280, 480)
        );
        assert_eq!(
            DisplayModel::Turing35.canvas_size(Orientation::Landscape, DisplayResolutionPreset::Hd1280x720),
            (480, 320)
        );
        assert_eq!(
            DisplayModel::Turing88.canvas_size(Orientation::Landscape, DisplayResolutionPreset::Hd1280x720),
            (1920, 480)
        );
        assert_eq!(
            DisplayModel::MonitorWindow.canvas_size(Orientation::Landscape, DisplayResolutionPreset::Fhd1920x1080),
            (1920, 1080)
        );
        assert_eq!(
            DisplayModel::WebDisplay.canvas_size(Orientation::Landscape, DisplayResolutionPreset::Qhd2560x1440),
            (2560, 1440)
        );
        assert_eq!(
            DisplayModel::MonitorWindow.canvas_size(Orientation::Landscape, DisplayResolutionPreset::Uhd3840x2160),
            (3840, 2160)
        );
        assert_eq!(DisplayModel::MonitorWindow.profile().max_fps, 60);
        assert_eq!(DisplayModel::WebDisplay.profile().max_fps, 30);
        assert_eq!(DisplayModel::MiraboxD69.profile().max_fps, 10);
    }
}
