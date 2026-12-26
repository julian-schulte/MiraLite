use crate::config::{AppConfig, DashboardView, Orientation};
use crate::i18n;
use crate::plugins::sysmon::format_rate;
use crate::plugins::wow::{format_gold, format_gold_delta};
use crate::plugins::DashboardSnapshot;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use anyhow::{Context, Result};
use image::{DynamicImage, RgbaImage};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use std::fs;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

const EMBEDDED_SANS: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk.ttf");
const EMBEDDED_MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono.ttf");

// Tech Noir OLED palette (high-contrast obsidian carbon + cold phosphor mint)
const VOID_BG: [u8; 4] = [6, 7, 9, 255];
const PANEL_TINT: [u8; 4] = [13, 15, 18, 224];
const GRID_LINE: [u8; 4] = [31, 36, 44, 255];
const TICK_MARK: [u8; 4] = [66, 76, 90, 255];
const SEG_OFF: [u8; 4] = [23, 27, 34, 255];

const TXT_PRIMARY: [u8; 3] = [242, 244, 247];
const TXT_SECONDARY: [u8; 3] = [148, 158, 172];
const TXT_MUTED: [u8; 3] = [96, 106, 120];

const SIGNAL_MINT: [u8; 3] = [46, 230, 166];
const SIGNAL_AMBER: [u8; 3] = [242, 169, 59];
const SIGNAL_RED: [u8; 3] = [240, 72, 72];
const SIGNAL_ICE: [u8; 3] = [186, 212, 232];

#[derive(Clone, Copy)]
enum FontKind {
    Sans,
    Mono,
}

pub struct DashboardRenderer {
    sans: Option<FontArc>,
    mono: Option<FontArc>,
}

impl Default for DashboardRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl DashboardRenderer {
    pub fn new() -> Self {
        let sans = FontArc::try_from_slice(EMBEDDED_SANS)
            .ok()
            .or_else(load_fallback_sans);
        let mono = FontArc::try_from_slice(EMBEDDED_MONO)
            .ok()
            .or_else(|| sans.clone());
        if sans.is_none() {
            tracing::warn!("No font available; text will be omitted");
        }
        Self { sans, mono }
    }

    /// Render the selected dashboard view into a canvas RGBA image (`1280x480` or `480x1280`).
    pub fn render_canvas(
        &self,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        bg_frame: Option<&RgbaImage>,
        view: DashboardView,
        carousel_indicator: Option<(usize, usize)>,
    ) -> RgbaImage {
        let (w, h) = cfg.device.orientation.canvas_size();
        let mut pixmap = Pixmap::new(w, h).expect("valid pixmap size");

        // 1. Background: true obsidian OLED or custom image/GIF with dim scrim
        if let Some(bg) = bg_frame {
            if bg.width() == w && bg.height() == h {
                pixmap.data_mut().copy_from_slice(bg.as_raw());
            }
            let alpha = (cfg.background.dim_opacity.clamp(0.0, 0.95) * 255.0) as u8;
            fill_rect(
                &mut pixmap,
                0.0,
                0.0,
                w as f32,
                h as f32,
                Color::from_rgba8(6, 7, 9, alpha),
            );
        } else {
            fill_rect(
                &mut pixmap,
                0.0,
                0.0,
                w as f32,
                h as f32,
                rgba(VOID_BG),
            );
            // Subtle machined carbon inner frame (hairline perimeter + corner reticles)
            draw_frame_outline(&mut pixmap, 10.0, 10.0, w as f32 - 20.0, h as f32 - 20.0);
        }

        match view {
            DashboardView::Overview => self.render_overview(&mut pixmap, w, h, cfg, snap),
            DashboardView::BigClock => self.render_big_clock(&mut pixmap, w, h, cfg, snap),
            DashboardView::BigSysmon => self.render_big_sysmon(&mut pixmap, w, h, cfg, snap),
            DashboardView::BigBambu => self.render_big_bambu(&mut pixmap, w, h, cfg, snap),
            DashboardView::BigMedia => self.render_big_media(&mut pixmap, w, h, cfg, snap),
            DashboardView::BigWow => self.render_big_wow(&mut pixmap, w, h, cfg, snap),
        }

        if let Some((idx, total)) = carousel_indicator {
            if total > 1 {
                draw_carousel_ticks(&mut pixmap, w as f32, h as f32, idx, total);
            }
        }

        RgbaImage::from_raw(w, h, pixmap.take()).expect("rgba buffer size matches")
    }

    fn render_overview(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
    ) {
        let lang = cfg.general.language;
        let show_bambu = cfg.bambulab.enabled && cfg.widgets.bambulab;
        let has_bg = cfg.background.image_path.is_some();

        match cfg.device.orientation {
            Orientation::Landscape => {
                let m = 10.0;
                let inner_w = w as f32 - m * 2.0;
                let bar_h = if cfg.widgets.media { 50.0 } else { 0.0 };
                let main_h = h as f32 - m * 2.0 - bar_h;

                if has_bg {
                    fill_rect(pixmap, m, m, inner_w, main_h + bar_h, rgba(PANEL_TINT));
                    draw_frame_outline(pixmap, m, m, inner_w, main_h + bar_h);
                }

                if show_bambu {
                    // 3-zone architectural hairline split
                    let c1_w = 426.0;
                    let c2_w = 414.0;
                    let c3_w = inner_w - c1_w - c2_w;
                    let x1 = m;
                    let x2 = x1 + c1_w;
                    let x3 = x2 + c2_w;

                    draw_vline(pixmap, x2, m, main_h, rgba(GRID_LINE));
                    draw_vline(pixmap, x3, m, main_h, rgba(GRID_LINE));
                    draw_cross_tick(pixmap, x2, m + main_h * 0.5);
                    draw_cross_tick(pixmap, x3, m + main_h * 0.5);

                    self.draw_clock_weather_zone(pixmap, x1, m, c1_w, main_h, cfg, snap, false);
                    self.draw_sysmon_zone(pixmap, x2, m, c2_w, main_h, cfg, snap, false);
                    self.draw_bambu_zone(pixmap, x3, m, c3_w, main_h, cfg, snap);
                } else {
                    // Adaptive 2-zone editorial split when Bambu is disabled
                    let c1_w = 590.0;
                    let c2_w = inner_w - c1_w;
                    let x1 = m;
                    let x2 = x1 + c1_w;

                    draw_vline(pixmap, x2, m, main_h, rgba(GRID_LINE));
                    draw_cross_tick(pixmap, x2, m + main_h * 0.5);

                    self.draw_clock_weather_zone(pixmap, x1, m, c1_w, main_h, cfg, snap, true);
                    self.draw_sysmon_zone(pixmap, x2, m, c2_w, main_h, cfg, snap, true);
                }

                if cfg.widgets.media {
                    let by = m + main_h;
                    draw_hline(pixmap, m, by, inner_w, rgba(GRID_LINE));
                    let play_col = if snap.media.is_playing {
                        SIGNAL_MINT
                    } else {
                        TXT_MUTED
                    };
                    draw_media_glyph(pixmap, m + 24.0, by + 17.0, 14.0, snap.media.is_playing, play_col);
                    self.draw_text(
                        pixmap,
                        FontKind::Sans,
                        &i18n::t(lang, "canvas.media_short"),
                        m + 52.0,
                        by + 30.0,
                        14.0,
                        TXT_MUTED,
                    );
                    self.draw_text(
                        pixmap,
                        FontKind::Sans,
                        &truncate(&snap.media.display_line(lang), 78),
                        m + 124.0,
                        by + 31.0,
                        19.0,
                        TXT_PRIMARY,
                    );
                }
            }
            Orientation::Portrait => {
                let m = 10.0;
                let inner_w = w as f32 - m * 2.0;
                let inner_h = h as f32 - m * 2.0;

                if has_bg {
                    fill_rect(pixmap, m, m, inner_w, inner_h, rgba(PANEL_TINT));
                    draw_frame_outline(pixmap, m, m, inner_w, inner_h);
                }

                let mut y = m;
                let h_clock = 326.0;
                self.draw_clock_weather_zone(pixmap, m, y, inner_w, h_clock, cfg, snap, false);
                y += h_clock;
                draw_hline(pixmap, m, y, inner_w, rgba(GRID_LINE));

                let h_sys = if show_bambu { 344.0 } else { 540.0 };
                self.draw_sysmon_zone(pixmap, m, y, inner_w, h_sys, cfg, snap, !show_bambu);
                y += h_sys;

                if show_bambu {
                    draw_hline(pixmap, m, y, inner_w, rgba(GRID_LINE));
                    let h_bambu = 410.0;
                    self.draw_bambu_zone(pixmap, m, y, inner_w, h_bambu, cfg, snap);
                    y += h_bambu;
                }

                if cfg.widgets.media && y + 90.0 <= m + inner_h {
                    draw_hline(pixmap, m, y, inner_w, rgba(GRID_LINE));
                    let play_col = if snap.media.is_playing {
                        SIGNAL_MINT
                    } else {
                        TXT_MUTED
                    };
                    draw_media_glyph(pixmap, m + 24.0, y + 26.0, 14.0, snap.media.is_playing, play_col);
                    self.draw_text(
                        pixmap,
                        FontKind::Sans,
                        &i18n::t(lang, "canvas.media_header"),
                        m + 50.0,
                        y + 39.0,
                        14.0,
                        TXT_MUTED,
                    );
                    self.draw_text(
                        pixmap,
                        FontKind::Sans,
                        &truncate(&snap.media.display_line(lang), 28),
                        m + 24.0,
                        y + 82.0,
                        23.0,
                        TXT_PRIMARY,
                    );
                }
            }
        }
    }

    fn render_big_clock(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
    ) {
        let lang = cfg.general.language;
        let m = 10.0;
        let iw = w as f32 - m * 2.0;
        let ih = h as f32 - m * 2.0;
        if cfg.background.image_path.is_some() {
            fill_rect(pixmap, m, m, iw, ih, rgba(PANEL_TINT));
            draw_frame_outline(pixmap, m, m, iw, ih);
        }

        let temp = snap
            .weather
            .temperature_c
            .map(|t| format!("{t:.1}°"))
            .unwrap_or_else(|| "--°".to_string());
        let date_line = snap.clock.date_line(lang);
        let hum = snap
            .weather
            .humidity_pct
            .map(|v| v.to_string())
            .unwrap_or_else(|| "--".into());
        let wind = snap
            .weather
            .wind_kmh
            .map(|v| format!("{v:.0}"))
            .unwrap_or_else(|| "--".into());
        let extra = i18n::t_args(
            lang,
            "canvas.weather_extra_big",
            &[("humidity", &hum), ("wind", &wind)],
        );
        let cond = snap.weather.condition_label(lang);

        match cfg.device.orientation {
            Orientation::Landscape => {
                let split_x = m + 790.0;
                draw_vline(pixmap, split_x, m, ih, rgba(GRID_LINE));
                draw_cross_tick(pixmap, split_x, m + ih * 0.5);

                // Left: Monumental tabular clock
                draw_led_square(pixmap, m + 40.0, m + 36.0, SIGNAL_MINT);
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.clock_header"),
                    m + 56.0,
                    m + 46.0,
                    15.0,
                    TXT_MUTED,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &snap.clock.time_str,
                    m + 36.0,
                    m + 270.0,
                    198.0,
                    TXT_PRIMARY,
                );
                let sec_x =
                    m + 36.0 + self.measure_text(FontKind::Mono, &snap.clock.time_str, 198.0) + 16.0;
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!(":{}", snap.clock.seconds_str),
                    sec_x,
                    m + 266.0,
                    58.0,
                    SIGNAL_MINT,
                );
                draw_hline(pixmap, m + 40.0, m + 322.0, 700.0, rgba(GRID_LINE));
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &date_line,
                    m + 40.0,
                    m + 374.0,
                    34.0,
                    TXT_SECONDARY,
                );

                // Right: Weather instrument block
                let rx = split_x + 40.0;
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &snap.weather.city.to_uppercase(),
                    rx,
                    m + 46.0,
                    16.0,
                    TXT_MUTED,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &temp,
                    rx - 4.0,
                    m + 204.0,
                    118.0,
                    TXT_PRIMARY,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &truncate(&cond, 18),
                    rx,
                    m + 276.0,
                    34.0,
                    SIGNAL_MINT,
                );
                draw_hline(pixmap, rx, m + 322.0, iw - (rx - m) - 40.0, rgba(GRID_LINE));
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &extra,
                    rx,
                    m + 370.0,
                    20.0,
                    TXT_SECONDARY,
                );
            }
            Orientation::Portrait => {
                let x = m + 32.0;
                draw_led_square(pixmap, x, m + 38.0, SIGNAL_MINT);
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.clock_header"),
                    x + 16.0,
                    m + 48.0,
                    16.0,
                    TXT_MUTED,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &snap.clock.time_str,
                    x - 4.0,
                    m + 250.0,
                    124.0,
                    TXT_PRIMARY,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!(":{}", snap.clock.seconds_str),
                    x,
                    m + 328.0,
                    50.0,
                    SIGNAL_MINT,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &date_line,
                    x,
                    m + 412.0,
                    30.0,
                    TXT_SECONDARY,
                );

                let wy = m + 530.0;
                draw_hline(pixmap, m, wy, iw, rgba(GRID_LINE));
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &snap.weather.city.to_uppercase(),
                    x,
                    wy + 52.0,
                    18.0,
                    TXT_MUTED,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &temp,
                    x - 4.0,
                    wy + 206.0,
                    118.0,
                    TXT_PRIMARY,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &truncate(&cond, 18),
                    x,
                    wy + 280.0,
                    34.0,
                    SIGNAL_MINT,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &extra,
                    x,
                    wy + 348.0,
                    20.0,
                    TXT_SECONDARY,
                );
            }
        }
    }

    fn render_big_sysmon(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
    ) {
        let lang = cfg.general.language;
        let m = 10.0;
        let iw = w as f32 - m * 2.0;
        let ih = h as f32 - m * 2.0;
        if cfg.background.image_path.is_some() {
            fill_rect(pixmap, m, m, iw, ih, rgba(PANEL_TINT));
            draw_frame_outline(pixmap, m, m, iw, ih);
        }

        let cpu_temp = snap
            .sysmon
            .cpu_temp
            .map(|t| format!("{t:.0}°C"))
            .unwrap_or_default();
        let gpu_pct_str = snap
            .sysmon
            .gpu_usage
            .map(|u| format!("{u:.0}%"))
            .unwrap_or_else(|| "--".to_string());
        let gpu_temp = snap
            .sysmon
            .gpu_temp
            .map(|t| format!("{t:.0}°C"))
            .unwrap_or_default();
        let gpu_frac = snap.sysmon.gpu_usage.unwrap_or(0.0) / 100.0;

        match cfg.device.orientation {
            Orientation::Landscape => {
                let split_x = m + iw * 0.5;
                draw_vline(pixmap, split_x, m, ih, rgba(GRID_LINE));

                let lx = m + 38.0;
                let lw = (split_x - m) - 76.0;
                let rx = split_x + 38.0;
                let rw = (m + iw - split_x) - 76.0;

                // Header row
                draw_led_square(pixmap, lx, m + 34.0, SIGNAL_MINT);
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.sysmon_header"),
                    lx + 16.0,
                    m + 44.0,
                    15.0,
                    TXT_MUTED,
                );
                self.draw_text_right(
                    pixmap,
                    FontKind::Mono,
                    &snap.clock.time_str,
                    rx + rw,
                    m + 46.0,
                    24.0,
                    TXT_MUTED,
                );

                // Left: CPU + Live Trace + GPU
                self.draw_text(pixmap, FontKind::Sans, "CPU", lx, m + 106.0, 22.0, TXT_SECONDARY);
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!("{:.0}%", snap.sysmon.cpu_usage),
                    lx + 68.0,
                    m + 114.0,
                    48.0,
                    TXT_PRIMARY,
                );
                if !cpu_temp.is_empty() {
                    self.draw_text_right(
                        pixmap,
                        FontKind::Mono,
                        &cpu_temp,
                        lx + lw,
                        m + 108.0,
                        28.0,
                        thermal_color(snap.sysmon.cpu_temp.unwrap_or(0.0)),
                    );
                }
                draw_segmented_bar(
                    pixmap,
                    lx,
                    m + 132.0,
                    lw,
                    22.0,
                    28,
                    snap.sysmon.cpu_usage / 100.0,
                    load_color(snap.sysmon.cpu_usage),
                );
                draw_cpu_trace(pixmap, lx, m + 168.0, lw, 68.0, &snap.sysmon.cpu_history);

                draw_hline(pixmap, lx, m + 258.0, lw, rgba(GRID_LINE));

                self.draw_text(pixmap, FontKind::Sans, "GPU", lx, m + 318.0, 22.0, TXT_SECONDARY);
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &gpu_pct_str,
                    lx + 68.0,
                    m + 326.0,
                    48.0,
                    TXT_PRIMARY,
                );
                if !gpu_temp.is_empty() {
                    self.draw_text_right(
                        pixmap,
                        FontKind::Mono,
                        &gpu_temp,
                        lx + lw,
                        m + 320.0,
                        28.0,
                        thermal_color(snap.sysmon.gpu_temp.unwrap_or(0.0)),
                    );
                }
                draw_segmented_bar(
                    pixmap,
                    lx,
                    m + 346.0,
                    lw,
                    22.0,
                    28,
                    gpu_frac,
                    load_color(snap.sysmon.gpu_usage.unwrap_or(0.0)),
                );

                // Right: RAM + Network
                self.draw_text(pixmap, FontKind::Sans, "RAM", rx, m + 106.0, 22.0, TXT_SECONDARY);
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!("{:.0}%", snap.sysmon.ram_percent),
                    rx + 74.0,
                    m + 114.0,
                    48.0,
                    TXT_PRIMARY,
                );
                draw_segmented_bar(
                    pixmap,
                    rx,
                    m + 132.0,
                    rw,
                    22.0,
                    28,
                    snap.sysmon.ram_percent / 100.0,
                    load_color(snap.sysmon.ram_percent),
                );
                let used = format!("{:.1}", snap.sysmon.ram_used_gb);
                let total = format!("{:.0}", snap.sysmon.ram_total_gb);
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &i18n::t_args(lang, "canvas.ram_used", &[("used", &used), ("total", &total)]),
                    rx,
                    m + 194.0,
                    22.0,
                    TXT_SECONDARY,
                );

                draw_hline(pixmap, rx, m + 258.0, rw, rgba(GRID_LINE));
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.network"),
                    rx,
                    m + 294.0,
                    15.0,
                    TXT_MUTED,
                );
                self.draw_text(pixmap, FontKind::Sans, "DL", rx, m + 348.0, 20.0, TXT_MUTED);
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format_rate(snap.sysmon.net_down_kbps),
                    rx + 42.0,
                    m + 354.0,
                    36.0,
                    SIGNAL_MINT,
                );
                self.draw_text(pixmap, FontKind::Sans, "UL", rx, m + 404.0, 20.0, TXT_MUTED);
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format_rate(snap.sysmon.net_up_kbps),
                    rx + 42.0,
                    m + 410.0,
                    32.0,
                    SIGNAL_ICE,
                );
            }
            Orientation::Portrait => {
                let x = m + 28.0;
                let bw = iw - 56.0;
                draw_led_square(pixmap, x, m + 36.0, SIGNAL_MINT);
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.sysmon_header"),
                    x + 16.0,
                    m + 46.0,
                    16.0,
                    TXT_MUTED,
                );

                self.draw_text(pixmap, FontKind::Sans, "CPU", x, m + 122.0, 22.0, TXT_SECONDARY);
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!("{:.0}%", snap.sysmon.cpu_usage),
                    x,
                    m + 198.0,
                    64.0,
                    TXT_PRIMARY,
                );
                if !cpu_temp.is_empty() {
                    self.draw_text_right(
                        pixmap,
                        FontKind::Mono,
                        &cpu_temp,
                        x + bw,
                        m + 194.0,
                        32.0,
                        thermal_color(snap.sysmon.cpu_temp.unwrap_or(0.0)),
                    );
                }
                draw_segmented_bar(
                    pixmap,
                    x,
                    m + 220.0,
                    bw,
                    24.0,
                    22,
                    snap.sysmon.cpu_usage / 100.0,
                    load_color(snap.sysmon.cpu_usage),
                );
                draw_cpu_trace(pixmap, x, m + 262.0, bw, 92.0, &snap.sysmon.cpu_history);

                draw_hline(pixmap, m, m + 392.0, iw, rgba(GRID_LINE));

                self.draw_text(pixmap, FontKind::Sans, "GPU", x, m + 452.0, 22.0, TXT_SECONDARY);
                self.draw_text(pixmap, FontKind::Mono, &gpu_pct_str, x, m + 522.0, 56.0, TXT_PRIMARY);
                if !gpu_temp.is_empty() {
                    self.draw_text_right(
                        pixmap,
                        FontKind::Mono,
                        &gpu_temp,
                        x + bw,
                        m + 518.0,
                        32.0,
                        thermal_color(snap.sysmon.gpu_temp.unwrap_or(0.0)),
                    );
                }
                draw_segmented_bar(
                    pixmap,
                    x,
                    m + 544.0,
                    bw,
                    24.0,
                    22,
                    gpu_frac,
                    load_color(snap.sysmon.gpu_usage.unwrap_or(0.0)),
                );

                draw_hline(pixmap, m, m + 616.0, iw, rgba(GRID_LINE));

                self.draw_text(pixmap, FontKind::Sans, "RAM", x, m + 676.0, 22.0, TXT_SECONDARY);
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!("{:.0}%", snap.sysmon.ram_percent),
                    x,
                    m + 746.0,
                    56.0,
                    TXT_PRIMARY,
                );
                self.draw_text_right(
                    pixmap,
                    FontKind::Mono,
                    &format!("{:.1}/{:.0}G", snap.sysmon.ram_used_gb, snap.sysmon.ram_total_gb),
                    x + bw,
                    m + 742.0,
                    26.0,
                    TXT_SECONDARY,
                );
                draw_segmented_bar(
                    pixmap,
                    x,
                    m + 768.0,
                    bw,
                    24.0,
                    22,
                    snap.sysmon.ram_percent / 100.0,
                    load_color(snap.sysmon.ram_percent),
                );

                draw_hline(pixmap, m, m + 840.0, iw, rgba(GRID_LINE));
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.network"),
                    x,
                    m + 892.0,
                    16.0,
                    TXT_MUTED,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!("DL  {}", format_rate(snap.sysmon.net_down_kbps)),
                    x,
                    m + 962.0,
                    38.0,
                    SIGNAL_MINT,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!("UL  {}", format_rate(snap.sysmon.net_up_kbps)),
                    x,
                    m + 1028.0,
                    34.0,
                    SIGNAL_ICE,
                );
            }
        }
    }

    fn render_big_bambu(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
    ) {
        let lang = cfg.general.language;
        let b = &snap.bambulab;
        let m = 10.0;
        let iw = w as f32 - m * 2.0;
        let ih = h as f32 - m * 2.0;
        if cfg.background.image_path.is_some() {
            fill_rect(pixmap, m, m, iw, ih, rgba(PANEL_TINT));
            draw_frame_outline(pixmap, m, m, iw, ih);
        }

        let header = if cfg.bambulab.printer_name.is_empty() {
            "BAMBU LAB X2D"
        } else {
            &cfg.bambulab.printer_name
        };
        let state_col = bambu_state_color(&b.gcode_state);
        let status_lbl = b.status_label(lang);
        let job = if b.subtask_name.is_empty() {
            i18n::t(lang, "canvas.bambu_no_job")
        } else {
            truncate(&b.subtask_name, 34)
        };
        let na = format!("{:.0}", b.nozzle_temp);
        let nb = format!("{:.0}", b.nozzle_temp_2.unwrap_or(b.nozzle_target));
        let nozzle = i18n::t_args(lang, "canvas.bambu_nozzle", &[("a", &na), ("b", &nb)]);
        let bed_s = format!("{:.0}", b.bed_temp);
        let bed_ch = if let Some(ch_t) = b.chamber_temp {
            let ch_s = format!("{ch_t:.0}");
            i18n::t_args(
                lang,
                "canvas.bambu_bed_chamber",
                &[("bed", &bed_s), ("chamber", &ch_s)],
            )
        } else {
            let tgt_s = format!("{:.0}", b.bed_target);
            i18n::t_args(lang, "canvas.bambu_bed", &[("bed", &bed_s), ("target", &tgt_s)])
        };
        let l_cur = b.layer_num.to_string();
        let l_tot = b.total_layer_num.to_string();
        let rem = b.format_remaining();

        match cfg.device.orientation {
            Orientation::Landscape => {
                let x = m + 40.0;
                let rx_end = m + iw - 40.0;
                draw_led_square(pixmap, x, m + 36.0, state_col);
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &header.to_uppercase(),
                    x + 16.0,
                    m + 46.0,
                    16.0,
                    TXT_MUTED,
                );
                self.draw_text_right(
                    pixmap,
                    FontKind::Mono,
                    &snap.clock.time_str,
                    rx_end,
                    m + 46.0,
                    24.0,
                    TXT_MUTED,
                );

                self.draw_text(pixmap, FontKind::Sans, &status_lbl, x, m + 150.0, 72.0, state_col);
                self.draw_text_right(
                    pixmap,
                    FontKind::Mono,
                    &format!("{}%", b.mc_percent),
                    rx_end,
                    m + 158.0,
                    108.0,
                    TXT_PRIMARY,
                );

                draw_segmented_bar(
                    pixmap,
                    x,
                    m + 186.0,
                    iw - 80.0,
                    30.0,
                    48,
                    b.mc_percent as f32 / 100.0,
                    state_col,
                );

                draw_hline(pixmap, m, m + 244.0, iw, rgba(GRID_LINE));
                let split_x = m + 720.0;
                draw_vline(pixmap, split_x, m + 244.0, ih - 244.0, rgba(GRID_LINE));

                self.draw_text(pixmap, FontKind::Sans, &job, x, m + 302.0, 34.0, TXT_PRIMARY);
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &i18n::t_args(
                        lang,
                        "canvas.bambu_meta",
                        &[("layer", &l_cur), ("total", &l_tot), ("remaining", &rem)],
                    ),
                    x,
                    m + 354.0,
                    24.0,
                    TXT_SECONDARY,
                );
                if let Some(ams) = &b.ams_active_tray {
                    self.draw_text(pixmap, FontKind::Mono, ams, x, m + 404.0, 22.0, SIGNAL_MINT);
                } else if !b.connected && cfg.bambulab.enabled {
                    let conn = i18n::t(lang, "canvas.bambu_connecting");
                    let err = b.last_error.as_deref().unwrap_or(&conn);
                    self.draw_text(
                        pixmap,
                        FontKind::Sans,
                        &truncate(err, 46),
                        x,
                        m + 404.0,
                        20.0,
                        SIGNAL_AMBER,
                    );
                }

                let tx = split_x + 36.0;
                self.draw_text(pixmap, FontKind::Mono, &nozzle, tx, m + 314.0, 28.0, TXT_PRIMARY);
                self.draw_text(pixmap, FontKind::Mono, &bed_ch, tx, m + 366.0, 23.0, TXT_SECONDARY);
            }
            Orientation::Portrait => {
                let x = m + 28.0;
                let bw = iw - 56.0;
                draw_led_square(pixmap, x, m + 36.0, state_col);
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &header.to_uppercase(),
                    x + 16.0,
                    m + 46.0,
                    16.0,
                    TXT_MUTED,
                );

                self.draw_text(pixmap, FontKind::Sans, &status_lbl, x, m + 164.0, 60.0, state_col);
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!("{}%", b.mc_percent),
                    x - 4.0,
                    m + 306.0,
                    112.0,
                    TXT_PRIMARY,
                );
                draw_segmented_bar(
                    pixmap,
                    x,
                    m + 340.0,
                    bw,
                    30.0,
                    24,
                    b.mc_percent as f32 / 100.0,
                    state_col,
                );

                draw_hline(pixmap, m, m + 410.0, iw, rgba(GRID_LINE));
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &truncate(&job, 22),
                    x,
                    m + 478.0,
                    32.0,
                    TXT_PRIMARY,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &i18n::t_args(lang, "canvas.bambu_layer", &[("layer", &l_cur), ("total", &l_tot)]),
                    x,
                    m + 544.0,
                    28.0,
                    TXT_SECONDARY,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &i18n::t_args(lang, "canvas.bambu_remaining", &[("remaining", &rem)]),
                    x,
                    m + 608.0,
                    34.0,
                    SIGNAL_MINT,
                );

                draw_hline(pixmap, m, m + 670.0, iw, rgba(GRID_LINE));
                self.draw_text(pixmap, FontKind::Mono, &nozzle, x, m + 748.0, 30.0, TXT_PRIMARY);
                self.draw_text(pixmap, FontKind::Mono, &bed_ch, x, m + 812.0, 24.0, TXT_SECONDARY);
                if let Some(ams) = &b.ams_active_tray {
                    self.draw_text(pixmap, FontKind::Mono, ams, x, m + 888.0, 28.0, SIGNAL_MINT);
                }
            }
        }
    }

    fn render_big_media(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
    ) {
        let lang = cfg.general.language;
        let m = 10.0;
        let iw = w as f32 - m * 2.0;
        let ih = h as f32 - m * 2.0;
        if cfg.background.image_path.is_some() {
            fill_rect(pixmap, m, m, iw, ih, rgba(PANEL_TINT));
            draw_frame_outline(pixmap, m, m, iw, ih);
        }

        let status_txt = if snap.media.is_playing {
            i18n::t(lang, "canvas.media_playing")
        } else {
            i18n::t(lang, "canvas.media_paused")
        };
        let status_col = if snap.media.is_playing {
            SIGNAL_MINT
        } else {
            TXT_MUTED
        };
        let idle_title = i18n::t(lang, "canvas.media_idle");
        let idle_hint = i18n::t(lang, "canvas.media_hint");
        let title = if snap.media.title.is_empty() {
            idle_title.as_str()
        } else {
            &snap.media.title
        };
        let artist = if snap.media.artist.is_empty() {
            idle_hint.as_str()
        } else {
            &snap.media.artist
        };

        match cfg.device.orientation {
            Orientation::Landscape => {
                let x = m + 44.0;
                draw_media_glyph(pixmap, x, m + 42.0, 20.0, snap.media.is_playing, status_col);
                self.draw_text(pixmap, FontKind::Sans, &status_txt, x + 34.0, m + 59.0, 18.0, status_col);
                self.draw_text_right(
                    pixmap,
                    FontKind::Mono,
                    &snap.clock.time_str,
                    m + iw - 44.0,
                    m + 62.0,
                    32.0,
                    TXT_MUTED,
                );
                draw_hline(pixmap, m, m + 92.0, iw, rgba(GRID_LINE));

                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &truncate(title, 28),
                    x,
                    m + 242.0,
                    72.0,
                    TXT_PRIMARY,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &truncate(artist, 42),
                    x,
                    m + 326.0,
                    40.0,
                    TXT_SECONDARY,
                );
            }
            Orientation::Portrait => {
                let x = m + 28.0;
                draw_media_glyph(pixmap, x, m + 42.0, 20.0, snap.media.is_playing, status_col);
                self.draw_text(pixmap, FontKind::Sans, &status_txt, x + 34.0, m + 59.0, 18.0, status_col);
                self.draw_text(pixmap, FontKind::Mono, &snap.clock.time_str, x, m + 188.0, 88.0, TXT_PRIMARY);
                draw_hline(pixmap, m, m + 248.0, iw, rgba(GRID_LINE));
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &truncate(title, 18),
                    x,
                    m + 412.0,
                    52.0,
                    TXT_PRIMARY,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &truncate(artist, 22),
                    x,
                    m + 494.0,
                    34.0,
                    TXT_SECONDARY,
                );
            }
        }
    }

    fn render_big_wow(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
    ) {
        let lang = cfg.general.language;
        let wow = &snap.wow;
        let m = 10.0;
        let iw = w as f32 - m * 2.0;
        let ih = h as f32 - m * 2.0;
        if cfg.background.image_path.is_some() {
            fill_rect(pixmap, m, m, iw, ih, rgba(PANEL_TINT));
            draw_frame_outline(pixmap, m, m, iw, ih);
        }

        let src_col = match wow.source {
            crate::plugins::wow::WowDataSource::LivePixel => SIGNAL_MINT,
            crate::plugins::wow::WowDataSource::SavedVariables => SIGNAL_ICE,
            crate::plugins::wow::WowDataSource::None => TXT_MUTED,
        };
        let char_header = if wow.char_name.is_empty() {
            i18n::t(lang, "canvas.wow_default_title")
        } else if wow.level > 0 {
            format!("{}   LVL {}", wow.char_name.to_uppercase(), wow.level)
        } else {
            wow.char_name.to_uppercase()
        };
        let zone_line = if !wow.zone.is_empty() {
            wow.zone.clone()
        } else if wow.source == crate::plugins::wow::WowDataSource::None {
            i18n::t(lang, "canvas.wow_wait_hint")
        } else {
            "Azeroth".to_string()
        };
        let gold_str = format_gold(wow.money_copper);
        let delta = wow.session_delta_copper();
        let delta_fmt = format_gold_delta(delta);
        let delta_str = i18n::t_args(lang, "canvas.wow_session", &[("delta", &delta_fmt)]);
        let delta_col = if delta > 0 {
            SIGNAL_MINT
        } else if delta < 0 {
            SIGNAL_RED
        } else {
            TXT_MUTED
        };
        let src_badge = wow.source.badge_label(lang);

        let bag_col = if wow.bag_free <= 5 && wow.bag_total > 0 {
            SIGNAL_RED
        } else if wow.bag_free <= 12 && wow.bag_total > 0 {
            SIGNAL_AMBER
        } else {
            SIGNAL_MINT
        };
        let dur_col = if wow.durability_pct < 30 {
            SIGNAL_RED
        } else if wow.durability_pct < 60 {
            SIGNAL_AMBER
        } else {
            SIGNAL_MINT
        };

        match cfg.device.orientation {
            Orientation::Landscape => {
                let split_x = m + 710.0;
                draw_vline(pixmap, split_x, m, ih, rgba(GRID_LINE));

                let lx = m + 40.0;
                draw_led_square(pixmap, lx, m + 36.0, src_col);
                self.draw_text(pixmap, FontKind::Sans, &char_header, lx + 16.0, m + 46.0, 18.0, TXT_SECONDARY);
                self.draw_text_right(
                    pixmap,
                    FontKind::Mono,
                    &src_badge,
                    split_x - 32.0,
                    m + 46.0,
                    16.0,
                    src_col,
                );
                self.draw_text_right(
                    pixmap,
                    FontKind::Mono,
                    &snap.clock.time_str,
                    m + iw - 36.0,
                    m + 46.0,
                    22.0,
                    TXT_MUTED,
                );

                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.wow_gold"),
                    lx,
                    m + 108.0,
                    16.0,
                    TXT_MUTED,
                );
                self.draw_text(pixmap, FontKind::Mono, &gold_str, lx - 2.0, m + 206.0, 82.0, SIGNAL_AMBER);
                self.draw_text(pixmap, FontKind::Mono, &delta_str, lx, m + 266.0, 28.0, delta_col);

                draw_hline(pixmap, lx, m + 306.0, split_x - lx - 32.0, rgba(GRID_LINE));
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &truncate(&zone_line, 34),
                    lx,
                    m + 354.0,
                    26.0,
                    TXT_SECONDARY,
                );

                if wow.has_mail {
                    self.draw_text(
                        pixmap,
                        FontKind::Mono,
                        &i18n::t(lang, "canvas.wow_mail"),
                        lx,
                        m + 404.0,
                        22.0,
                        SIGNAL_AMBER,
                    );
                }
                if wow.item_level > 0 {
                    let ix = if wow.has_mail { lx + 170.0 } else { lx };
                    self.draw_text(
                        pixmap,
                        FontKind::Mono,
                        &format!("iLvl {}", wow.item_level),
                        ix,
                        m + 404.0,
                        22.0,
                        TXT_PRIMARY,
                    );
                }

                // Right: Bags + Durability
                let rx = split_x + 36.0;
                let rw = (m + iw - rx) - 36.0;

                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.wow_bags_free"),
                    rx,
                    m + 108.0,
                    16.0,
                    TXT_MUTED,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!("{} / {}", wow.bag_free, wow.bag_total),
                    rx,
                    m + 176.0,
                    56.0,
                    TXT_PRIMARY,
                );
                draw_segmented_bar(pixmap, rx, m + 198.0, rw, 24.0, 24, wow.bag_used_frac(), bag_col);

                draw_hline(pixmap, rx, m + 256.0, rw, rgba(GRID_LINE));
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.wow_durability"),
                    rx,
                    m + 296.0,
                    16.0,
                    TXT_MUTED,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!("{}%", wow.durability_pct),
                    rx,
                    m + 360.0,
                    56.0,
                    TXT_PRIMARY,
                );
                draw_segmented_bar(
                    pixmap,
                    rx,
                    m + 382.0,
                    rw,
                    24.0,
                    24,
                    wow.durability_pct as f32 / 100.0,
                    dur_col,
                );
            }
            Orientation::Portrait => {
                let x = m + 28.0;
                let bw = iw - 56.0;
                draw_led_square(pixmap, x, m + 36.0, src_col);
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &truncate(&char_header, 22),
                    x + 16.0,
                    m + 46.0,
                    18.0,
                    TXT_SECONDARY,
                );
                self.draw_text(pixmap, FontKind::Mono, &src_badge, x, m + 88.0, 18.0, src_col);

                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.wow_gold"),
                    x,
                    m + 174.0,
                    18.0,
                    TXT_MUTED,
                );
                self.draw_text(pixmap, FontKind::Mono, &gold_str, x, m + 258.0, 60.0, SIGNAL_AMBER);
                self.draw_text(pixmap, FontKind::Mono, &delta_str, x, m + 318.0, 28.0, delta_col);

                draw_hline(pixmap, m, m + 372.0, iw, rgba(GRID_LINE));
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.wow_bags_short"),
                    x,
                    m + 432.0,
                    18.0,
                    TXT_MUTED,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!("{} / {}", wow.bag_free, wow.bag_total),
                    x,
                    m + 510.0,
                    60.0,
                    TXT_PRIMARY,
                );
                draw_segmented_bar(pixmap, x, m + 538.0, bw, 28.0, 22, wow.bag_used_frac(), bag_col);

                draw_hline(pixmap, m, m + 610.0, iw, rgba(GRID_LINE));
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &i18n::t(lang, "canvas.wow_durability"),
                    x,
                    m + 668.0,
                    18.0,
                    TXT_MUTED,
                );
                self.draw_text(
                    pixmap,
                    FontKind::Mono,
                    &format!("{}%", wow.durability_pct),
                    x,
                    m + 746.0,
                    60.0,
                    TXT_PRIMARY,
                );
                draw_segmented_bar(
                    pixmap,
                    x,
                    m + 774.0,
                    bw,
                    28.0,
                    22,
                    wow.durability_pct as f32 / 100.0,
                    dur_col,
                );

                draw_hline(pixmap, m, m + 848.0, iw, rgba(GRID_LINE));
                if wow.item_level > 0 {
                    let ilvl = wow.item_level.to_string();
                    self.draw_text(
                        pixmap,
                        FontKind::Mono,
                        &i18n::t_args(lang, "canvas.wow_ilvl", &[("ilvl", &ilvl)]),
                        x,
                        m + 914.0,
                        30.0,
                        TXT_PRIMARY,
                    );
                }
                self.draw_text(
                    pixmap,
                    FontKind::Sans,
                    &truncate(&zone_line, 24),
                    x,
                    m + 976.0,
                    26.0,
                    TXT_SECONDARY,
                );
                if wow.has_mail {
                    self.draw_text(
                        pixmap,
                        FontKind::Mono,
                        &i18n::t(lang, "canvas.wow_mail"),
                        x,
                        m + 1046.0,
                        30.0,
                        SIGNAL_AMBER,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_clock_weather_zone(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        wide: bool,
    ) {
        let lang = cfg.general.language;
        let px = x + 26.0;
        let inner_w = w - 52.0;

        if cfg.widgets.clock {
            draw_led_square(pixmap, px, y + 24.0, SIGNAL_MINT);
            self.draw_text(
                pixmap,
                FontKind::Sans,
                &i18n::t(lang, "canvas.clock_header"),
                px + 16.0,
                y + 34.0,
                14.0,
                TXT_MUTED,
            );
            let time_size = if wide { 126.0 } else { 88.0 };
            let time_y = if wide { y + 168.0 } else { y + 128.0 };
            self.draw_text(
                pixmap,
                FontKind::Mono,
                &snap.clock.time_str,
                px - 4.0,
                time_y,
                time_size,
                TXT_PRIMARY,
            );
            let sec_x = px + self.measure_text(FontKind::Mono, &snap.clock.time_str, time_size) + 8.0;
            self.draw_text(
                pixmap,
                FontKind::Mono,
                &format!(":{}", snap.clock.seconds_str),
                sec_x,
                time_y - 4.0,
                if wide { 38.0 } else { 28.0 },
                SIGNAL_MINT,
            );
            self.draw_text(
                pixmap,
                FontKind::Sans,
                &snap.clock.date_line(lang),
                px,
                time_y + 44.0,
                if wide { 24.0 } else { 20.0 },
                TXT_SECONDARY,
            );
        }

        if cfg.widgets.weather {
            let wy = y + h - 122.0;
            draw_hline(pixmap, px, wy - 14.0, inner_w, rgba(GRID_LINE));
            let temp = snap
                .weather
                .temperature_c
                .map(|t| format!("{t:.1}°"))
                .unwrap_or_else(|| "--°".to_string());
            self.draw_text(
                pixmap,
                FontKind::Sans,
                &snap.weather.city.to_uppercase(),
                px,
                wy + 16.0,
                14.0,
                TXT_MUTED,
            );
            self.draw_text(
                pixmap,
                FontKind::Mono,
                &temp,
                px - 2.0,
                wy + 78.0,
                52.0,
                TXT_PRIMARY,
            );
            let hum = snap
                .weather
                .humidity_pct
                .map(|v| v.to_string())
                .unwrap_or_else(|| "--".into());
            let wind = snap
                .weather
                .wind_kmh
                .map(|v| format!("{v:.0}"))
                .unwrap_or_else(|| "--".into());
            let extra = i18n::t_args(
                lang,
                "canvas.weather_extra",
                &[("humidity", &hum), ("wind", &wind)],
            );
            self.draw_text_right(
                pixmap,
                FontKind::Sans,
                &truncate(&snap.weather.condition_label(lang), 18),
                px + inner_w,
                wy + 48.0,
                21.0,
                SIGNAL_MINT,
            );
            self.draw_text_right(
                pixmap,
                FontKind::Mono,
                &extra,
                px + inner_w,
                wy + 78.0,
                15.0,
                TXT_SECONDARY,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_sysmon_zone(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        show_trace: bool,
    ) {
        let lang = cfg.general.language;
        let px = x + 26.0;
        let bw = w - 52.0;

        draw_led_square(pixmap, px, y + 24.0, SIGNAL_MINT);
        self.draw_text(
            pixmap,
            FontKind::Sans,
            &i18n::t(lang, "canvas.system_header"),
            px + 16.0,
            y + 34.0,
            14.0,
            TXT_MUTED,
        );
        if !cfg.widgets.sysmon {
            self.draw_text(
                pixmap,
                FontKind::Sans,
                &i18n::t(lang, "canvas.disabled"),
                px,
                y + 84.0,
                20.0,
                TXT_MUTED,
            );
            return;
        }

        let segs = if bw > 460.0 { 32 } else { 22 };

        // CPU
        self.draw_text(pixmap, FontKind::Sans, "CPU", px, y + 78.0, 18.0, TXT_SECONDARY);
        let cpu_val = match snap.sysmon.cpu_temp {
            Some(t) => format!("{:.0}%  {t:.0}°C", snap.sysmon.cpu_usage),
            None => format!("{:.0}%", snap.sysmon.cpu_usage),
        };
        self.draw_text_right(
            pixmap,
            FontKind::Mono,
            &cpu_val,
            px + bw,
            y + 78.0,
            22.0,
            TXT_PRIMARY,
        );
        draw_segmented_bar(
            pixmap,
            px,
            y + 92.0,
            bw,
            16.0,
            segs,
            snap.sysmon.cpu_usage / 100.0,
            load_color(snap.sysmon.cpu_usage),
        );

        let mut next_y = y + 150.0;
        if show_trace && h >= 360.0 {
            draw_cpu_trace(pixmap, px, y + 120.0, bw, 56.0, &snap.sysmon.cpu_history);
            next_y = y + 214.0;
        }

        // GPU
        self.draw_text(pixmap, FontKind::Sans, "GPU", px, next_y, 18.0, TXT_SECONDARY);
        let gpu_val = match (snap.sysmon.gpu_usage, snap.sysmon.gpu_temp) {
            (Some(u), Some(t)) => format!("{u:.0}%  {t:.0}°C"),
            (None, Some(t)) => format!("{t:.0}°C"),
            _ => "--".to_string(),
        };
        self.draw_text_right(pixmap, FontKind::Mono, &gpu_val, px + bw, next_y, 22.0, TXT_PRIMARY);
        draw_segmented_bar(
            pixmap,
            px,
            next_y + 14.0,
            bw,
            16.0,
            segs,
            snap.sysmon.gpu_usage.unwrap_or(0.0) / 100.0,
            load_color(snap.sysmon.gpu_usage.unwrap_or(0.0)),
        );

        // RAM
        let ram_y = next_y + 72.0;
        self.draw_text(pixmap, FontKind::Sans, "RAM", px, ram_y, 18.0, TXT_SECONDARY);
        self.draw_text_right(
            pixmap,
            FontKind::Mono,
            &format!("{:.1}/{:.0} GB", snap.sysmon.ram_used_gb, snap.sysmon.ram_total_gb),
            px + bw,
            ram_y,
            20.0,
            TXT_PRIMARY,
        );
        draw_segmented_bar(
            pixmap,
            px,
            ram_y + 14.0,
            bw,
            16.0,
            segs,
            snap.sysmon.ram_percent / 100.0,
            load_color(snap.sysmon.ram_percent),
        );

        // Network footer line
        let net_y = y + h - 30.0;
        draw_hline(pixmap, px, net_y - 30.0, bw, rgba(GRID_LINE));
        self.draw_text(
            pixmap,
            FontKind::Mono,
            &format!("DL {}", format_rate(snap.sysmon.net_down_kbps)),
            px,
            net_y,
            18.0,
            SIGNAL_MINT,
        );
        self.draw_text_right(
            pixmap,
            FontKind::Mono,
            &format!("UL {}", format_rate(snap.sysmon.net_up_kbps)),
            px + bw,
            net_y,
            18.0,
            SIGNAL_ICE,
        );
    }

    fn draw_bambu_zone(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
    ) {
        let lang = cfg.general.language;
        let b = &snap.bambulab;
        let px = x + 26.0;
        let bw = w - 52.0;
        let header = if cfg.bambulab.printer_name.is_empty() {
            "BAMBU LAB X2D"
        } else {
            &cfg.bambulab.printer_name
        };
        let state_col = bambu_state_color(&b.gcode_state);

        draw_led_square(pixmap, px, y + 24.0, state_col);
        self.draw_text(
            pixmap,
            FontKind::Sans,
            &header.to_uppercase(),
            px + 16.0,
            y + 34.0,
            14.0,
            TXT_MUTED,
        );

        self.draw_text(
            pixmap,
            FontKind::Sans,
            &b.status_label(lang),
            px,
            y + 84.0,
            32.0,
            state_col,
        );
        self.draw_text_right(
            pixmap,
            FontKind::Mono,
            &format!("{}%", b.mc_percent),
            px + bw,
            y + 86.0,
            38.0,
            TXT_PRIMARY,
        );

        draw_segmented_bar(
            pixmap,
            px,
            y + 104.0,
            bw,
            18.0,
            24,
            b.mc_percent as f32 / 100.0,
            state_col,
        );

        let job = if b.subtask_name.is_empty() {
            i18n::t(lang, "canvas.bambu_no_job")
        } else {
            truncate(&b.subtask_name, 28)
        };
        self.draw_text(pixmap, FontKind::Sans, &job, px, y + 162.0, 20.0, TXT_PRIMARY);

        let l_cur = b.layer_num.to_string();
        let l_tot = b.total_layer_num.to_string();
        let rem = b.format_remaining();
        let meta = i18n::t_args(
            lang,
            "canvas.bambu_meta",
            &[("layer", &l_cur), ("total", &l_tot), ("remaining", &rem)],
        );
        self.draw_text(pixmap, FontKind::Mono, &meta, px, y + 198.0, 16.0, TXT_SECONDARY);

        let therm_y = y + 232.0;
        draw_hline(pixmap, px, therm_y, bw, rgba(GRID_LINE));

        let na = format!("{:.0}", b.nozzle_temp);
        let nb = format!("{:.0}", b.nozzle_temp_2.unwrap_or(b.nozzle_target));
        let nozzle = i18n::t_args(lang, "canvas.bambu_nozzle", &[("a", &na), ("b", &nb)]);
        self.draw_text(pixmap, FontKind::Mono, &nozzle, px, therm_y + 38.0, 19.0, TXT_PRIMARY);

        let bed_s = format!("{:.0}", b.bed_temp);
        let bed_ch = if let Some(ch) = b.chamber_temp {
            let ch_s = format!("{ch:.0}");
            i18n::t_args(
                lang,
                "canvas.bambu_bed_chamber",
                &[("bed", &bed_s), ("chamber", &ch_s)],
            )
        } else {
            let tgt_s = format!("{:.0}", b.bed_target);
            i18n::t_args(lang, "canvas.bambu_bed", &[("bed", &bed_s), ("target", &tgt_s)])
        };
        self.draw_text(pixmap, FontKind::Mono, &bed_ch, px, therm_y + 72.0, 16.0, TXT_SECONDARY);

        let foot_y = y + h - 30.0;
        if let Some(ams) = &b.ams_active_tray {
            self.draw_text(pixmap, FontKind::Mono, ams, px, foot_y, 17.0, SIGNAL_MINT);
        } else if !b.connected {
            let conn = i18n::t(lang, "canvas.bambu_connecting");
            let err = b.last_error.as_deref().unwrap_or(&conn);
            self.draw_text(
                pixmap,
                FontKind::Sans,
                &truncate(err, 34),
                px,
                foot_y,
                15.0,
                SIGNAL_AMBER,
            );
        }
    }

    pub fn encode_for_hardware(&self, canvas: &RgbaImage, cfg: &AppConfig) -> Result<(Vec<u8>, u16, u16)> {
        let mut img = DynamicImage::ImageRgba8(canvas.clone());
        if cfg.device.orientation == Orientation::Landscape && cfg.device.rotate_landscape_for_hardware {
            img = img.rotate90();
        }
        let w = img.width() as u16;
        let h = img.height() as u16;
        let rgb = img.to_rgb8();
        let mut jpeg_bytes = Vec::with_capacity(64 * 1024);
        let mut enc = Encoder::new(&mut jpeg_bytes, cfg.device.jpeg_quality);
        enc.set_sampling_factor(SamplingFactor::F_2_2); // Baseline 4:2:0 (matches D69 firmware)
        enc.encode(rgb.as_raw(), w, h, ColorType::Rgb)
            .context("JPEG 4:2:0 encoding failed")?;
        Ok((jpeg_bytes, w, h))
    }

    fn font_for(&self, kind: FontKind) -> Option<&FontArc> {
        match kind {
            FontKind::Sans => self.sans.as_ref(),
            FontKind::Mono => self.mono.as_ref().or(self.sans.as_ref()),
        }
    }

    fn measure_text(&self, kind: FontKind, text: &str, size: f32) -> f32 {
        let Some(font) = self.font_for(kind) else {
            return 0.0;
        };
        let scale = PxScale::from(size);
        let scaled = font.as_scaled(scale);
        let mut w = 0.0;
        let mut prev = None;
        for ch in text.chars() {
            let gid = scaled.glyph_id(ch);
            if let Some(p) = prev {
                w += scaled.kern(p, gid);
            }
            w += scaled.h_advance(gid);
            prev = Some(gid);
        }
        w
    }

    fn draw_text_right(
        &self,
        pixmap: &mut Pixmap,
        kind: FontKind,
        text: &str,
        right_x: f32,
        y_baseline: f32,
        size: f32,
        rgb: [u8; 3],
    ) {
        let width = self.measure_text(kind, text, size);
        self.draw_text(pixmap, kind, text, right_x - width, y_baseline, size, rgb);
    }

    fn draw_text(
        &self,
        pixmap: &mut Pixmap,
        kind: FontKind,
        text: &str,
        x: f32,
        y_baseline: f32,
        size: f32,
        rgb: [u8; 3],
    ) {
        let Some(font) = self.font_for(kind) else {
            return;
        };
        let scale = PxScale::from(size);
        let scaled = font.as_scaled(scale);
        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        let data = pixmap.data_mut();

        let mut cursor_x = x;
        let mut prev_id = None;
        for ch in text.chars() {
            let gid = scaled.glyph_id(ch);
            if let Some(prev) = prev_id {
                cursor_x += scaled.kern(prev, gid);
            }
            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(cursor_x, y_baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, coverage| {
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    if px >= 0 && px < pw && py >= 0 && py < ph {
                        let idx = ((py * pw + px) * 4) as usize;
                        let a = coverage.clamp(0.0, 1.0);
                        let inv = 1.0 - a;
                        data[idx] = (rgb[0] as f32 * a + data[idx] as f32 * inv) as u8;
                        data[idx + 1] = (rgb[1] as f32 * a + data[idx + 1] as f32 * inv) as u8;
                        data[idx + 2] = (rgb[2] as f32 * a + data[idx + 2] as f32 * inv) as u8;
                        data[idx + 3] = 255;
                    }
                });
            }
            cursor_x += scaled.h_advance(gid);
            prev_id = Some(gid);
        }
    }
}

fn rgba(c: [u8; 4]) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], c[3])
}

fn rgb_solid(c: [u8; 3]) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], 255)
}

fn load_color(pct: f32) -> [u8; 3] {
    if pct >= 88.0 {
        SIGNAL_RED
    } else if pct >= 70.0 {
        SIGNAL_AMBER
    } else {
        SIGNAL_MINT
    }
}

fn thermal_color(temp_c: f32) -> [u8; 3] {
    if temp_c >= 82.0 {
        SIGNAL_RED
    } else if temp_c >= 68.0 {
        SIGNAL_AMBER
    } else {
        TXT_SECONDARY
    }
}

fn bambu_state_color(gcode_state: &str) -> [u8; 3] {
    match gcode_state {
        "RUNNING" => SIGNAL_MINT,
        "PAUSE" | "PREPARE" => SIGNAL_AMBER,
        "FAILED" => SIGNAL_RED,
        "FINISH" => SIGNAL_ICE,
        _ => TXT_MUTED,
    }
}

fn fill_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Color) {
    let Some(rect) = Rect::from_xywh(x, y, w, h) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = false;
    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
}

fn draw_hline(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, color: Color) {
    fill_rect(pixmap, x, y, w, 1.0, color);
}

fn draw_vline(pixmap: &mut Pixmap, x: f32, y: f32, h: f32, color: Color) {
    fill_rect(pixmap, x, y, 1.0, h, color);
}

fn draw_frame_outline(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32) {
    let line = rgba(GRID_LINE);
    draw_hline(pixmap, x, y, w, line);
    draw_hline(pixmap, x, y + h - 1.0, w, line);
    draw_vline(pixmap, x, y, h, line);
    draw_vline(pixmap, x + w - 1.0, y, h, line);

    // Subtle machined corner registration marks
    let tick = rgba(TICK_MARK);
    let len = 8.0;
    draw_hline(pixmap, x, y, len, tick);
    draw_vline(pixmap, x, y, len, tick);
    draw_hline(pixmap, x + w - len, y, len, tick);
    draw_vline(pixmap, x + w - 1.0, y, len, tick);
    draw_hline(pixmap, x, y + h - 1.0, len, tick);
    draw_vline(pixmap, x, y + h - len, len, tick);
    draw_hline(pixmap, x + w - len, y + h - 1.0, len, tick);
    draw_vline(pixmap, x + w - 1.0, y + h - len, len, tick);
}

fn draw_cross_tick(pixmap: &mut Pixmap, cx: f32, cy: f32) {
    let tick = rgba(TICK_MARK);
    fill_rect(pixmap, cx - 4.0, cy, 9.0, 1.0, tick);
    fill_rect(pixmap, cx, cy - 4.0, 1.0, 9.0, tick);
}

fn draw_led_square(pixmap: &mut Pixmap, x: f32, y: f32, color: [u8; 3]) {
    fill_rect(pixmap, x, y, 8.0, 8.0, rgb_solid(color));
}

fn draw_media_glyph(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    size: f32,
    playing: bool,
    color: [u8; 3],
) {
    let col = rgb_solid(color);
    if playing {
        let mut pb = PathBuilder::new();
        pb.move_to(x, y);
        pb.line_to(x + size * 0.85, y + size * 0.5);
        pb.line_to(x, y + size);
        pb.close();
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(col);
            paint.anti_alias = true;
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    } else {
        let bar_w = (size * 0.28).max(3.0);
        fill_rect(pixmap, x, y, bar_w, size, col);
        fill_rect(pixmap, x + size * 0.52, y, bar_w, size, col);
    }
}

/// Precision segmented LED/LCD hardware bar meter (zero rounded pill bars).
#[allow(clippy::too_many_arguments)]
fn draw_segmented_bar(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    segments: usize,
    frac: f32,
    color: [u8; 3],
) {
    let segs = segments.max(4);
    let gap = 3.0;
    let seg_w = ((w - gap * (segs.saturating_sub(1) as f32)) / segs as f32).max(2.0);
    let lit = ((frac.clamp(0.0, 1.0)) * segs as f32).round() as usize;

    let on_col = rgb_solid(color);
    let off_col = rgba(SEG_OFF);

    for i in 0..segs {
        let sx = x + (i as f32) * (seg_w + gap);
        fill_rect(pixmap, sx, y, seg_w, h, if i < lit { on_col } else { off_col });
    }
}

/// Real-time CPU telemetry trace inside a hairline oscilloscope frame.
fn draw_cpu_trace(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, history: &[f32]) {
    fill_rect(pixmap, x, y, w, h, Color::from_rgba8(10, 12, 15, 255));
    draw_hline(pixmap, x, y, w, rgba(GRID_LINE));
    draw_hline(pixmap, x, y + h - 1.0, w, rgba(GRID_LINE));
    draw_hline(
        pixmap,
        x,
        y + h * 0.5,
        w,
        Color::from_rgba8(24, 29, 36, 255),
    );

    if history.len() < 2 {
        return;
    }

    let n = history.len();
    let step_x = w / (n - 1) as f32;
    let mut pb_line = PathBuilder::new();
    let mut pb_fill = PathBuilder::new();

    for (i, &val) in history.iter().enumerate() {
        let px = x + i as f32 * step_x;
        let norm = (val / 100.0).clamp(0.0, 1.0);
        let py = y + h - 3.0 - norm * (h - 6.0);
        if i == 0 {
            pb_line.move_to(px, py);
            pb_fill.move_to(px, y + h - 1.0);
            pb_fill.line_to(px, py);
        } else {
            pb_line.line_to(px, py);
            pb_fill.line_to(px, py);
        }
    }
    pb_fill.line_to(x + w, y + h - 1.0);
    pb_fill.close();

    if let Some(fill_path) = pb_fill.finish() {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(SIGNAL_MINT[0], SIGNAL_MINT[1], SIGNAL_MINT[2], 32));
        paint.anti_alias = true;
        pixmap.fill_path(&fill_path, &paint, FillRule::Winding, Transform::identity(), None);
    }

    if let Some(line_path) = pb_line.finish() {
        let mut paint = Paint::default();
        paint.set_color(rgb_solid(SIGNAL_MINT));
        paint.anti_alias = true;
        let stroke = Stroke {
            width: 2.0,
            ..Default::default()
        };
        pixmap.stroke_path(&line_path, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_carousel_ticks(pixmap: &mut Pixmap, w: f32, h: f32, active: usize, total: usize) {
    let active_w = 26.0;
    let idle_w = 10.0;
    let gap = 8.0;
    let total_w = active_w + ((total.saturating_sub(1)) as f32) * (idle_w + gap);
    let mut x = (w - total_w) * 0.5;
    let y = h - 6.0;

    for i in 0..total {
        let is_active = i == active % total;
        let tw = if is_active { active_w } else { idle_w };
        let th = if is_active { 3.0 } else { 2.0 };
        let col = if is_active {
            rgb_solid(SIGNAL_MINT)
        } else {
            rgba(TICK_MARK)
        };
        fill_rect(pixmap, x, y - th * 0.5, tw, th, col);
        x += tw + gap;
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn load_fallback_sans() -> Option<FontArc> {
    let candidates: &[&str] = &[
        r"C:\Windows\Fonts\bahnschrift.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
        "/System/Library/Fonts/SFNS.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    for path in candidates {
        if let Ok(bytes) = fs::read(path) {
            if let Ok(font) = FontArc::try_from_vec(bytes) {
                return Some(font);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_all_dashboard_views_and_encodes_420_jpeg() {
        let renderer = DashboardRenderer::new();
        let snap = DashboardSnapshot {
            clock: crate::plugins::clock::ClockState::now(),
            ..Default::default()
        };

        for orientation in [Orientation::Landscape, Orientation::Portrait] {
            let mut cfg = AppConfig::default();
            cfg.device.orientation = orientation;
            cfg.bambulab.enabled = true;
            let expected = orientation.canvas_size();
            for view in DashboardView::ALL {
                let canvas = renderer.render_canvas(&cfg, &snap, None, view, Some((0, 4)));
                assert_eq!((canvas.width(), canvas.height()), expected);
                let (jpeg, w, h) = renderer.encode_for_hardware(&canvas, &cfg).expect("jpeg ok");
                assert_eq!((w, h), (480, 1280));
                assert!(jpeg.starts_with(&[0xFF, 0xD8, 0xFF]));

                // Verify SOF0 (0xFF 0xC0) baseline marker uses 4:2:0 sampling (0x22, 0x11, 0x11).
                let mut i = 2;
                let mut found_420 = false;
                while i + 18 < jpeg.len() {
                    if jpeg[i] != 0xFF {
                        break;
                    }
                    let marker = jpeg[i + 1];
                    if marker == 0xD8 || marker == 0xD9 || marker == 0x00 {
                        i += 2;
                        continue;
                    }
                    let seg_len = u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]) as usize;
                    if marker == 0xC0 {
                        assert_eq!(jpeg[i + 11], 0x22);
                        assert_eq!(jpeg[i + 14], 0x11);
                        assert_eq!(jpeg[i + 17], 0x11);
                        found_420 = true;
                        break;
                    }
                    i += 2 + seg_len;
                }
                assert!(found_420, "expected baseline SOF0 4:2:0 JPEG for {view:?}");
            }
        }
    }
}
