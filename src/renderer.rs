use crate::config::{AppConfig, DashboardView, Orientation};
use crate::plugins::sysmon::format_rate;
use crate::plugins::wow::{format_gold, format_gold_delta};
use crate::plugins::DashboardSnapshot;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use anyhow::{Context, Result};
use image::{DynamicImage, RgbaImage};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use std::fs;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};

pub struct DashboardRenderer {
    font: Option<FontArc>,
}

impl Default for DashboardRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl DashboardRenderer {
    pub fn new() -> Self {
        let font = load_system_font();
        if font.is_none() {
            tracing::warn!("No system TTF font found; text will be omitted");
        }
        Self { font }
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

        // 1. Background (solid dark slate gradient or custom image/GIF)
        if let Some(bg) = bg_frame {
            if bg.width() == w && bg.height() == h {
                pixmap.data_mut().copy_from_slice(bg.as_raw());
            }
            // Dim overlay for legibility
            let alpha = (cfg.background.dim_opacity.clamp(0.0, 0.95) * 255.0) as u8;
            fill_rect(&mut pixmap, 0.0, 0.0, w as f32, h as f32, Color::from_rgba8(8, 12, 20, alpha));
        } else {
            fill_rect(&mut pixmap, 0.0, 0.0, w as f32, h as f32, Color::from_rgba8(11, 15, 25, 255));
            // Subtle accent glow strips
            fill_rounded_rect(
                &mut pixmap,
                -80.0,
                -100.0,
                520.0,
                320.0,
                160.0,
                Color::from_rgba8(32, 92, 210, 42),
            );
            fill_rounded_rect(
                &mut pixmap,
                (w as f32) - 420.0,
                (h as f32) - 220.0,
                520.0,
                320.0,
                160.0,
                Color::from_rgba8(16, 185, 129, 36),
            );
        }

        let card_bg = Color::from_rgba8(20, 27, 45, 212);
        let card_border = Color::from_rgba8(56, 72, 108, 160);
        let text_main = [241, 245, 249];
        let text_dim = [148, 163, 184];
        let accent_blue = [96, 165, 250];
        let accent_green = [52, 211, 153];
        let accent_amber = [251, 191, 36];
        let accent_red = [248, 113, 113];

        match view {
            DashboardView::Overview => {
                self.render_overview(
                    &mut pixmap,
                    w,
                    h,
                    cfg,
                    snap,
                    card_bg,
                    card_border,
                    text_main,
                    text_dim,
                    accent_blue,
                    accent_green,
                    accent_amber,
                    accent_red,
                );
            }
            DashboardView::BigClock => {
                self.render_big_clock(
                    &mut pixmap,
                    w,
                    h,
                    cfg,
                    snap,
                    card_bg,
                    card_border,
                    text_main,
                    text_dim,
                    accent_blue,
                );
            }
            DashboardView::BigSysmon => {
                self.render_big_sysmon(
                    &mut pixmap,
                    w,
                    h,
                    cfg,
                    snap,
                    card_bg,
                    card_border,
                    text_main,
                    text_dim,
                    accent_blue,
                    accent_green,
                );
            }
            DashboardView::BigBambu => {
                self.render_big_bambu(
                    &mut pixmap,
                    w,
                    h,
                    cfg,
                    snap,
                    card_bg,
                    card_border,
                    text_main,
                    text_dim,
                    accent_green,
                    accent_amber,
                    accent_red,
                );
            }
            DashboardView::BigMedia => {
                self.render_big_media(
                    &mut pixmap,
                    w,
                    h,
                    cfg,
                    snap,
                    card_bg,
                    card_border,
                    text_main,
                    text_dim,
                    accent_blue,
                    accent_green,
                );
            }
            DashboardView::BigWow => {
                self.render_big_wow(
                    &mut pixmap,
                    w,
                    h,
                    cfg,
                    snap,
                    card_bg,
                    card_border,
                    text_main,
                    text_dim,
                    accent_blue,
                    accent_green,
                    accent_amber,
                    accent_red,
                );
            }
        }

        if let Some((idx, total)) = carousel_indicator {
            if total > 1 {
                draw_carousel_dots(&mut pixmap, w as f32, h as f32, idx, total);
            }
        }

        RgbaImage::from_raw(w, h, pixmap.take()).expect("rgba buffer size matches")
    }

    #[allow(clippy::too_many_arguments)]
    fn render_overview(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        card_bg: Color,
        card_border: Color,
        text_main: [u8; 3],
        text_dim: [u8; 3],
        accent_blue: [u8; 3],
        accent_green: [u8; 3],
        accent_amber: [u8; 3],
        accent_red: [u8; 3],
    ) {
        match cfg.device.orientation {
            Orientation::Landscape => {
                // 3 main cards + bottom media bar on 1280x480
                let pad = 20.0;
                let gap = 18.0;
                let bar_h = if cfg.widgets.media { 58.0 } else { 0.0 };
                let card_h = (h as f32) - pad * 2.0 - if bar_h > 0.0 { bar_h + gap } else { 0.0 };
                let card_w = ((w as f32) - pad * 2.0 - gap * 2.0) / 3.0;

                // Card 1: Clock & Weather
                let x1 = pad;
                draw_card(pixmap, x1, pad, card_w, card_h, 18.0, card_bg, card_border);
                self.draw_clock_weather(
                    pixmap,
                    x1,
                    pad,
                    card_w,
                    card_h,
                    cfg,
                    snap,
                    text_main,
                    text_dim,
                    accent_blue,
                );

                // Card 2: System Monitor
                let x2 = pad + card_w + gap;
                draw_card(pixmap, x2, pad, card_w, card_h, 18.0, card_bg, card_border);
                self.draw_sysmon(
                    pixmap,
                    x2,
                    pad,
                    card_w,
                    card_h,
                    cfg,
                    snap,
                    text_main,
                    text_dim,
                    accent_blue,
                    accent_green,
                );

                // Card 3: Bambu Lab X2D
                let x3 = pad + (card_w + gap) * 2.0;
                draw_card(pixmap, x3, pad, card_w, card_h, 18.0, card_bg, card_border);
                self.draw_bambu(
                    pixmap,
                    x3,
                    pad,
                    card_w,
                    card_h,
                    cfg,
                    snap,
                    text_main,
                    text_dim,
                    accent_green,
                    accent_amber,
                    accent_red,
                );

                if cfg.widgets.media {
                    let by = pad + card_h + gap;
                    draw_card(pixmap, pad, by, (w as f32) - pad * 2.0, bar_h, 14.0, card_bg, card_border);
                    let badge_col = if snap.media.is_playing {
                        Color::from_rgba8(52, 211, 153, 255)
                    } else {
                        Color::from_rgba8(100, 116, 139, 255)
                    };
                    fill_rounded_rect(pixmap, pad + 18.0, by + 18.0, 22.0, 22.0, 11.0, badge_col);
                    self.draw_text(
                        pixmap,
                        "MEDIA",
                        pad + 54.0,
                        by + 36.0,
                        16.0,
                        accent_blue,
                    );
                    self.draw_text(
                        pixmap,
                        &truncate(&snap.media.display_line(), 72),
                        pad + 132.0,
                        by + 36.0,
                        20.0,
                        text_main,
                    );
                }
            }
            Orientation::Portrait => {
                // Stacked cards on 480x1280
                let pad = 20.0;
                let gap = 18.0;
                let card_w = (w as f32) - pad * 2.0;
                let mut y = pad;

                let h1 = 290.0;
                draw_card(pixmap, pad, y, card_w, h1, 18.0, card_bg, card_border);
                self.draw_clock_weather(pixmap, pad, y, card_w, h1, cfg, snap, text_main, text_dim, accent_blue);
                y += h1 + gap;

                let h2 = 340.0;
                draw_card(pixmap, pad, y, card_w, h2, 18.0, card_bg, card_border);
                self.draw_sysmon(pixmap, pad, y, card_w, h2, cfg, snap, text_main, text_dim, accent_blue, accent_green);
                y += h2 + gap;

                let h3 = 400.0;
                draw_card(pixmap, pad, y, card_w, h3, 18.0, card_bg, card_border);
                self.draw_bambu(pixmap, pad, y, card_w, h3, cfg, snap, text_main, text_dim, accent_green, accent_amber, accent_red);
                y += h3 + gap;

                if cfg.widgets.media && y + 100.0 <= h as f32 {
                    let h4 = (h as f32) - y - pad;
                    draw_card(pixmap, pad, y, card_w, h4, 18.0, card_bg, card_border);
                    self.draw_text(pixmap, "MEDIENWIEDERGABE", pad + 22.0, y + 40.0, 16.0, text_dim);
                    self.draw_text(
                        pixmap,
                        &truncate(&snap.media.display_line(), 30),
                        pad + 22.0,
                        y + 82.0,
                        22.0,
                        text_main,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_big_clock(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        card_bg: Color,
        card_border: Color,
        text_main: [u8; 3],
        text_dim: [u8; 3],
        accent_blue: [u8; 3],
    ) {
        let pad = 24.0;
        let cw = (w as f32) - pad * 2.0;
        let ch = (h as f32) - pad * 2.0;
        draw_card(pixmap, pad, pad, cw, ch, 24.0, card_bg, card_border);

        let temp = snap
            .weather
            .temperature_c
            .map(|t| format!("{t:.1}°C"))
            .unwrap_or_else(|| "--°C".to_string());
        let date_line = format!("{}, {}", snap.clock.weekday_str, snap.clock.date_str);
        let extra = format!(
            "LF {}%   •   Wind {} km/h",
            snap.weather.humidity_pct.map(|v| v.to_string()).unwrap_or_else(|| "--".into()),
            snap.weather.wind_kmh.map(|v| format!("{v:.0}")).unwrap_or_else(|| "--".into())
        );

        match cfg.device.orientation {
            Orientation::Landscape => {
                self.draw_text(pixmap, "UHRZEIT", pad + 42.0, pad + 56.0, 22.0, accent_blue);
                self.draw_text(pixmap, &snap.clock.time_str, pad + 40.0, pad + 260.0, 210.0, text_main);
                self.draw_text(pixmap, &snap.clock.seconds_str, pad + 615.0, pad + 250.0, 74.0, text_dim);
                self.draw_text(pixmap, &date_line, pad + 44.0, pad + 340.0, 40.0, text_dim);

                // Divider + weather block on right
                let dx = pad + 770.0;
                fill_rect(pixmap, dx, pad + 46.0, 2.0, ch - 92.0, Color::from_rgba8(71, 85, 105, 130));
                self.draw_text(pixmap, &snap.weather.city.to_uppercase(), dx + 42.0, pad + 56.0, 22.0, accent_blue);
                self.draw_text(pixmap, &temp, dx + 40.0, pad + 185.0, 102.0, text_main);
                self.draw_text(pixmap, &truncate(&snap.weather.condition, 18), dx + 42.0, pad + 256.0, 38.0, accent_blue);
                self.draw_text(pixmap, &extra, dx + 42.0, pad + 318.0, 24.0, text_dim);
            }
            Orientation::Portrait => {
                self.draw_text(pixmap, "UHRZEIT", pad + 30.0, pad + 58.0, 22.0, accent_blue);
                self.draw_text(pixmap, &snap.clock.time_str, pad + 28.0, pad + 240.0, 132.0, text_main);
                self.draw_text(pixmap, &format!(":{}", snap.clock.seconds_str), pad + 30.0, pad + 320.0, 56.0, text_dim);
                self.draw_text(pixmap, &date_line, pad + 30.0, pad + 400.0, 34.0, text_dim);

                let wy = pad + 520.0;
                fill_rect(pixmap, pad + 30.0, wy - 40.0, cw - 60.0, 2.0, Color::from_rgba8(71, 85, 105, 130));
                self.draw_text(pixmap, &snap.weather.city.to_uppercase(), pad + 30.0, wy + 18.0, 24.0, accent_blue);
                self.draw_text(pixmap, &temp, pad + 30.0, wy + 150.0, 108.0, text_main);
                self.draw_text(pixmap, &truncate(&snap.weather.condition, 16), pad + 30.0, wy + 224.0, 38.0, accent_blue);
                self.draw_text(pixmap, &extra, pad + 30.0, wy + 288.0, 24.0, text_dim);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_big_sysmon(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        card_bg: Color,
        card_border: Color,
        text_main: [u8; 3],
        text_dim: [u8; 3],
        accent_blue: [u8; 3],
        accent_green: [u8; 3],
    ) {
        let pad = 24.0;
        let cw = (w as f32) - pad * 2.0;
        let ch = (h as f32) - pad * 2.0;
        draw_card(pixmap, pad, pad, cw, ch, 24.0, card_bg, card_border);

        let cpu_temp = snap.sysmon.cpu_temp.map(|t| format!("  •  {t:.0}°C")).unwrap_or_default();
        let gpu_label = match (snap.sysmon.gpu_usage, snap.sysmon.gpu_temp) {
            (Some(u), Some(t)) => format!("GPU  {u:.0}%  •  {t:.0}°C"),
            (None, Some(t)) => format!("GPU  {t:.0}°C"),
            _ => "GPU  --".to_string(),
        };
        let gpu_frac = snap.sysmon.gpu_usage.unwrap_or(0.0) / 100.0;
        let net = format!(
            "DL {}    •    UL {}",
            format_rate(snap.sysmon.net_down_kbps),
            format_rate(snap.sysmon.net_up_kbps)
        );

        match cfg.device.orientation {
            Orientation::Landscape => {
                let col_w = (cw - 120.0) / 2.0;
                let lx = pad + 40.0;
                let rx = lx + col_w + 40.0;

                // Left: CPU + GPU
                self.draw_text(pixmap, "SYSTEM-MONITOR", lx, pad + 52.0, 22.0, accent_blue);
                self.draw_text(
                    pixmap,
                    &format!("CPU  {:.0}%{cpu_temp}", snap.sysmon.cpu_usage),
                    lx,
                    pad + 132.0,
                    52.0,
                    text_main,
                );
                draw_progress_bar(pixmap, lx, pad + 158.0, col_w, 30.0, snap.sysmon.cpu_usage / 100.0, Color::from_rgba8(59, 130, 246, 255));

                self.draw_text(pixmap, &gpu_label, lx, pad + 272.0, 52.0, text_main);
                draw_progress_bar(pixmap, lx, pad + 298.0, col_w, 30.0, gpu_frac, Color::from_rgba8(16, 185, 129, 255));

                // Right: RAM + Network
                self.draw_text(pixmap, &snap.clock.time_str, rx + col_w - 130.0, pad + 52.0, 34.0, text_dim);
                self.draw_text(
                    pixmap,
                    &format!("RAM  {:.0}%", snap.sysmon.ram_percent),
                    rx,
                    pad + 132.0,
                    52.0,
                    text_main,
                );
                draw_progress_bar(pixmap, rx, pad + 158.0, col_w, 30.0, snap.sysmon.ram_percent / 100.0, Color::from_rgba8(168, 85, 247, 255));
                self.draw_text(
                    pixmap,
                    &format!("{:.1} / {:.0} GB belegt", snap.sysmon.ram_used_gb, snap.sysmon.ram_total_gb),
                    rx,
                    pad + 228.0,
                    28.0,
                    text_dim,
                );
                self.draw_text(pixmap, "NETZWERK", rx, pad + 286.0, 20.0, accent_green);
                self.draw_text(pixmap, &net, rx, pad + 330.0, 34.0, accent_green);
            }
            Orientation::Portrait => {
                let bw = cw - 60.0;
                let x = pad + 30.0;
                self.draw_text(pixmap, "SYSTEM-MONITOR", x, pad + 58.0, 24.0, accent_blue);

                self.draw_text(
                    pixmap,
                    &format!("CPU {:.0}%", snap.sysmon.cpu_usage),
                    x,
                    pad + 170.0,
                    68.0,
                    text_main,
                );
                if let Some(t) = snap.sysmon.cpu_temp {
                    self.draw_text(pixmap, &format!("{t:.0}°C"), x, pad + 230.0, 40.0, text_dim);
                }
                draw_progress_bar(pixmap, x, pad + 260.0, bw, 32.0, snap.sysmon.cpu_usage / 100.0, Color::from_rgba8(59, 130, 246, 255));

                self.draw_text(pixmap, &gpu_label, x, pad + 400.0, 48.0, text_main);
                draw_progress_bar(pixmap, x, pad + 432.0, bw, 32.0, gpu_frac, Color::from_rgba8(16, 185, 129, 255));

                self.draw_text(
                    pixmap,
                    &format!("RAM {:.0}%", snap.sysmon.ram_percent),
                    x,
                    pad + 580.0,
                    60.0,
                    text_main,
                );
                self.draw_text(
                    pixmap,
                    &format!("{:.1} / {:.0} GB", snap.sysmon.ram_used_gb, snap.sysmon.ram_total_gb),
                    x,
                    pad + 640.0,
                    34.0,
                    text_dim,
                );
                draw_progress_bar(pixmap, x, pad + 670.0, bw, 32.0, snap.sysmon.ram_percent / 100.0, Color::from_rgba8(168, 85, 247, 255));

                self.draw_text(pixmap, "NETZWERK", x, pad + 820.0, 24.0, accent_green);
                self.draw_text(pixmap, &format!("DL {}", format_rate(snap.sysmon.net_down_kbps)), x, pad + 885.0, 46.0, text_main);
                self.draw_text(pixmap, &format!("UL {}", format_rate(snap.sysmon.net_up_kbps)), x, pad + 950.0, 46.0, accent_green);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_big_bambu(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        card_bg: Color,
        card_border: Color,
        text_main: [u8; 3],
        text_dim: [u8; 3],
        accent_green: [u8; 3],
        accent_amber: [u8; 3],
        accent_red: [u8; 3],
    ) {
        let b = &snap.bambulab;
        let pad = 24.0;
        let cw = (w as f32) - pad * 2.0;
        let ch = (h as f32) - pad * 2.0;
        draw_card(pixmap, pad, pad, cw, ch, 24.0, card_bg, card_border);

        let header = if cfg.bambulab.printer_name.is_empty() {
            "BAMBU LAB X2D"
        } else {
            &cfg.bambulab.printer_name
        };
        let state_col = match b.gcode_state.as_str() {
            "RUNNING" => accent_green,
            "PAUSE" | "PREPARE" => accent_amber,
            "FAILED" => accent_red,
            "FINISH" => [96, 165, 250],
            _ => text_dim,
        };
        let job = if b.subtask_name.is_empty() {
            "Kein aktiver Druck".to_string()
        } else {
            truncate(&b.subtask_name, 34)
        };
        let nozzle = if let Some(n2) = b.nozzle_temp_2 {
            format!("Nozzle  {:.0}° / {:.0}°C", b.nozzle_temp, n2)
        } else {
            format!("Nozzle  {:.0}° / {:.0}°C", b.nozzle_temp, b.nozzle_target)
        };
        let bed_ch = if let Some(ch_t) = b.chamber_temp {
            format!("Bett {:.0}°C  •  Kammer {:.0}°C", b.bed_temp, ch_t)
        } else {
            format!("Bett  {:.0}° / {:.0}°C", b.bed_temp, b.bed_target)
        };

        match cfg.device.orientation {
            Orientation::Landscape => {
                let x = pad + 42.0;
                self.draw_text(pixmap, &header.to_uppercase(), x, pad + 54.0, 24.0, accent_green);
                self.draw_text(pixmap, &snap.clock.time_str, pad + cw - 170.0, pad + 54.0, 34.0, text_dim);

                self.draw_text(pixmap, b.status_label_de(), x, pad + 152.0, 82.0, state_col);
                self.draw_text(
                    pixmap,
                    &format!("{}%", b.mc_percent),
                    pad + cw - 300.0,
                    pad + 162.0,
                    112.0,
                    text_main,
                );

                draw_progress_bar(
                    pixmap,
                    x,
                    pad + 188.0,
                    cw - 84.0,
                    34.0,
                    b.mc_percent as f32 / 100.0,
                    Color::from_rgba8(state_col[0], state_col[1], state_col[2], 255),
                );

                self.draw_text(pixmap, &job, x, pad + 278.0, 38.0, text_main);
                self.draw_text(
                    pixmap,
                    &format!("Layer {}/{}   •   Rest: {}", b.layer_num, b.total_layer_num, b.format_remaining()),
                    x,
                    pad + 328.0,
                    30.0,
                    text_dim,
                );

                self.draw_text(pixmap, &nozzle, pad + cw - 490.0, pad + 278.0, 30.0, text_main);
                self.draw_text(pixmap, &bed_ch, pad + cw - 490.0, pad + 328.0, 26.0, text_dim);
                if let Some(ams) = &b.ams_active_tray {
                    self.draw_text(pixmap, ams, x, pad + 382.0, 26.0, accent_green);
                } else if !b.connected && cfg.bambulab.enabled {
                    let err = b.last_error.as_deref().unwrap_or("Verbinde...");
                    self.draw_text(pixmap, &truncate(err, 58), x, pad + 382.0, 22.0, accent_amber);
                }
            }
            Orientation::Portrait => {
                let x = pad + 30.0;
                let bw = cw - 60.0;
                self.draw_text(pixmap, &header.to_uppercase(), x, pad + 58.0, 24.0, accent_green);
                self.draw_text(pixmap, b.status_label_de(), x, pad + 170.0, 68.0, state_col);
                self.draw_text(pixmap, &format!("{}%", b.mc_percent), x, pad + 315.0, 120.0, text_main);
                draw_progress_bar(
                    pixmap,
                    x,
                    pad + 350.0,
                    bw,
                    36.0,
                    b.mc_percent as f32 / 100.0,
                    Color::from_rgba8(state_col[0], state_col[1], state_col[2], 255),
                );
                self.draw_text(pixmap, &truncate(&job, 22), x, pad + 470.0, 36.0, text_main);
                self.draw_text(pixmap, &format!("Layer {}/{}", b.layer_num, b.total_layer_num), x, pad + 540.0, 34.0, text_dim);
                self.draw_text(pixmap, &format!("Rest: {}", b.format_remaining()), x, pad + 605.0, 40.0, accent_green);

                fill_rect(pixmap, x, pad + 665.0, bw, 2.0, Color::from_rgba8(71, 85, 105, 130));
                self.draw_text(pixmap, &nozzle, x, pad + 740.0, 36.0, text_main);
                self.draw_text(pixmap, &bed_ch, x, pad + 810.0, 30.0, text_dim);
                if let Some(ams) = &b.ams_active_tray {
                    self.draw_text(pixmap, ams, x, pad + 890.0, 32.0, accent_green);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_big_media(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        card_bg: Color,
        card_border: Color,
        text_main: [u8; 3],
        text_dim: [u8; 3],
        accent_blue: [u8; 3],
        accent_green: [u8; 3],
    ) {
        let pad = 24.0;
        let cw = (w as f32) - pad * 2.0;
        let ch = (h as f32) - pad * 2.0;
        draw_card(pixmap, pad, pad, cw, ch, 24.0, card_bg, card_border);

        let status_txt = if snap.media.is_playing { "LÄUFT JETZT" } else { "PAUSIERT / STILLE" };
        let status_col = if snap.media.is_playing { accent_green } else { text_dim };
        let title = if snap.media.title.is_empty() {
            "Keine Medienwiedergabe"
        } else {
            &snap.media.title
        };
        let artist = if snap.media.artist.is_empty() {
            "Starte Spotify, Music oder ein Video"
        } else {
            &snap.media.artist
        };

        match cfg.device.orientation {
            Orientation::Landscape => {
                let x = pad + 48.0;
                fill_rounded_rect(
                    pixmap,
                    x,
                    pad + 54.0,
                    26.0,
                    26.0,
                    13.0,
                    Color::from_rgba8(status_col[0], status_col[1], status_col[2], 255),
                );
                self.draw_text(pixmap, status_txt, x + 42.0, pad + 76.0, 26.0, status_col);
                self.draw_text(pixmap, &snap.clock.time_str, pad + cw - 200.0, pad + 78.0, 44.0, accent_blue);

                self.draw_text(pixmap, &truncate(title, 30), x, pad + 215.0, 74.0, text_main);
                self.draw_text(pixmap, &truncate(artist, 42), x, pad + 305.0, 46.0, text_dim);
            }
            Orientation::Portrait => {
                let x = pad + 30.0;
                self.draw_text(pixmap, status_txt, x, pad + 76.0, 28.0, status_col);
                self.draw_text(pixmap, &snap.clock.time_str, x, pad + 200.0, 96.0, accent_blue);
                fill_rect(pixmap, x, pad + 260.0, cw - 60.0, 2.0, Color::from_rgba8(71, 85, 105, 130));
                self.draw_text(pixmap, &truncate(title, 18), x, pad + 420.0, 56.0, text_main);
                self.draw_text(pixmap, &truncate(artist, 22), x, pad + 510.0, 38.0, text_dim);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_big_wow(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        card_bg: Color,
        card_border: Color,
        text_main: [u8; 3],
        text_dim: [u8; 3],
        accent_blue: [u8; 3],
        accent_green: [u8; 3],
        accent_amber: [u8; 3],
        accent_red: [u8; 3],
    ) {
        let wow = &snap.wow;
        let pad = 24.0;
        let cw = (w as f32) - pad * 2.0;
        let ch = (h as f32) - pad * 2.0;
        draw_card(pixmap, pad, pad, cw, ch, 24.0, card_bg, card_border);

        let gold_col = [250, 204, 21];
        let src_col = match wow.source {
            crate::plugins::wow::WowDataSource::LivePixel => accent_green,
            crate::plugins::wow::WowDataSource::SavedVariables => accent_blue,
            crate::plugins::wow::WowDataSource::None => text_dim,
        };
        let char_header = if wow.char_name.is_empty() {
            "WORLD OF WARCRAFT • FOREVER".to_string()
        } else if wow.level > 0 {
            format!("{} (LVL {})", wow.char_name.to_uppercase(), wow.level)
        } else {
            wow.char_name.to_uppercase()
        };
        let zone_line = if !wow.zone.is_empty() {
            wow.zone.clone()
        } else if wow.source == crate::plugins::wow::WowDataSource::None {
            "Warte auf MiraD69Bridge (/reload oder WoW starten)".to_string()
        } else {
            "Azeroth".to_string()
        };
        let gold_str = format_gold(wow.money_copper);
        let delta = wow.session_delta_copper();
        let delta_str = format!("Session: {}", format_gold_delta(delta));
        let delta_col = if delta > 0 {
            accent_green
        } else if delta < 0 {
            accent_red
        } else {
            text_dim
        };

        let bag_col = if wow.bag_free <= 5 && wow.bag_total > 0 {
            Color::from_rgba8(accent_red[0], accent_red[1], accent_red[2], 255)
        } else if wow.bag_free <= 12 && wow.bag_total > 0 {
            Color::from_rgba8(accent_amber[0], accent_amber[1], accent_amber[2], 255)
        } else {
            Color::from_rgba8(accent_blue[0], accent_blue[1], accent_blue[2], 255)
        };
        let dur_col = if wow.durability_pct < 30 {
            Color::from_rgba8(accent_red[0], accent_red[1], accent_red[2], 255)
        } else if wow.durability_pct < 60 {
            Color::from_rgba8(accent_amber[0], accent_amber[1], accent_amber[2], 255)
        } else {
            Color::from_rgba8(accent_green[0], accent_green[1], accent_green[2], 255)
        };

        match cfg.device.orientation {
            Orientation::Landscape => {
                let lx = pad + 42.0;
                self.draw_text(pixmap, &char_header, lx, pad + 54.0, 24.0, accent_blue);
                self.draw_text(pixmap, wow.source.badge_label(), pad + cw - 270.0, pad + 54.0, 22.0, src_col);
                self.draw_text(pixmap, &snap.clock.time_str, pad + cw - 155.0, pad + 54.0, 32.0, text_dim);

                // Left: Big Gold + Session delta + Zone
                self.draw_text(pixmap, "GOLD", lx, pad + 114.0, 20.0, text_dim);
                self.draw_text(pixmap, &gold_str, lx, pad + 215.0, 92.0, gold_col);
                self.draw_text(pixmap, &delta_str, lx, pad + 278.0, 32.0, delta_col);
                self.draw_text(pixmap, &truncate(&zone_line, 34), lx, pad + 340.0, 28.0, text_dim);

                if wow.has_mail {
                    fill_rounded_rect(pixmap, lx, pad + 362.0, 175.0, 36.0, 10.0, Color::from_rgba8(251, 191, 36, 48));
                    self.draw_text(pixmap, "NEUE POST!", lx + 18.0, pad + 388.0, 22.0, accent_amber);
                }
                if wow.item_level > 0 {
                    let ix = if wow.has_mail { lx + 205.0 } else { lx };
                    self.draw_text(pixmap, &format!("iLvl {}", wow.item_level), ix, pad + 388.0, 26.0, text_main);
                }

                // Right: Bags + Durability
                let rx = pad + 720.0;
                let rw = cw - 760.0;
                fill_rect(pixmap, rx - 34.0, pad + 76.0, 2.0, ch - 116.0, Color::from_rgba8(71, 85, 105, 130));

                self.draw_text(pixmap, "TASCHENPLÄTZE FREI", rx, pad + 114.0, 20.0, text_dim);
                self.draw_text(
                    pixmap,
                    &format!("{} / {}", wow.bag_free, wow.bag_total),
                    rx,
                    pad + 178.0,
                    60.0,
                    text_main,
                );
                draw_progress_bar(pixmap, rx, pad + 198.0, rw, 28.0, wow.bag_used_frac(), bag_col);

                self.draw_text(pixmap, "HALTBARKEIT", rx, pad + 286.0, 20.0, text_dim);
                self.draw_text(pixmap, &format!("{}%", wow.durability_pct), rx, pad + 346.0, 56.0, text_main);
                draw_progress_bar(pixmap, rx, pad + 366.0, rw, 28.0, wow.durability_pct as f32 / 100.0, dur_col);
            }
            Orientation::Portrait => {
                let x = pad + 30.0;
                let bw = cw - 60.0;
                self.draw_text(pixmap, &truncate(&char_header, 22), x, pad + 58.0, 24.0, accent_blue);
                self.draw_text(pixmap, wow.source.badge_label(), x, pad + 96.0, 22.0, src_col);

                self.draw_text(pixmap, "GOLD", x, pad + 185.0, 22.0, text_dim);
                self.draw_text(pixmap, &gold_str, x, pad + 275.0, 68.0, gold_col);
                self.draw_text(pixmap, &delta_str, x, pad + 335.0, 32.0, delta_col);

                fill_rect(pixmap, x, pad + 385.0, bw, 2.0, Color::from_rgba8(71, 85, 105, 130));
                self.draw_text(pixmap, "TASCHEN FREI", x, pad + 445.0, 24.0, text_dim);
                self.draw_text(pixmap, &format!("{} / {}", wow.bag_free, wow.bag_total), x, pad + 525.0, 68.0, text_main);
                draw_progress_bar(pixmap, x, pad + 555.0, bw, 32.0, wow.bag_used_frac(), bag_col);

                self.draw_text(pixmap, "HALTBARKEIT", x, pad + 675.0, 24.0, text_dim);
                self.draw_text(pixmap, &format!("{}%", wow.durability_pct), x, pad + 755.0, 68.0, text_main);
                draw_progress_bar(pixmap, x, pad + 785.0, bw, 32.0, wow.durability_pct as f32 / 100.0, dur_col);

                if wow.item_level > 0 {
                    self.draw_text(pixmap, &format!("Item-Level: {}", wow.item_level), x, pad + 900.0, 34.0, text_main);
                }
                self.draw_text(pixmap, &truncate(&zone_line, 24), x, pad + 965.0, 28.0, text_dim);
                if wow.has_mail {
                    self.draw_text(pixmap, "NEUE POST!", x, pad + 1040.0, 34.0, accent_amber);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_clock_weather(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        text_main: [u8; 3],
        text_dim: [u8; 3],
        accent_blue: [u8; 3],
    ) {
        if cfg.widgets.clock {
            self.draw_text(pixmap, "UHRZEIT", x + 24.0, y + 36.0, 15.0, accent_blue);
            self.draw_text(pixmap, &snap.clock.time_str, x + 24.0, y + 120.0, 86.0, text_main);
            self.draw_text(pixmap, &snap.clock.seconds_str, x + 278.0, y + 116.0, 32.0, text_dim);
            let date_line = format!("{}, {}", snap.clock.weekday_str, snap.clock.date_str);
            self.draw_text(pixmap, &date_line, x + 24.0, y + 158.0, 22.0, text_dim);
        }

        if cfg.widgets.weather {
            let wy = y + h - 125.0;
            fill_rect(pixmap, x + 24.0, wy - 20.0, w - 48.0, 1.5, Color::from_rgba8(71, 85, 105, 120));
            let temp = snap
                .weather
                .temperature_c
                .map(|t| format!("{t:.1}°C"))
                .unwrap_or_else(|| "--°C".to_string());
            self.draw_text(pixmap, &snap.weather.city, x + 24.0, wy + 18.0, 18.0, text_dim);
            self.draw_text(pixmap, &temp, x + 24.0, wy + 68.0, 44.0, text_main);
            self.draw_text(pixmap, &snap.weather.condition, x + 190.0, wy + 46.0, 20.0, accent_blue);
            let extra = format!(
                "LF {}%  •  {} km/h",
                snap.weather.humidity_pct.map(|v| v.to_string()).unwrap_or_else(|| "--".into()),
                snap.weather.wind_kmh.map(|v| format!("{v:.0}")).unwrap_or_else(|| "--".into())
            );
            self.draw_text(pixmap, &extra, x + 190.0, wy + 76.0, 16.0, text_dim);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_sysmon(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        _h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        text_main: [u8; 3],
        text_dim: [u8; 3],
        accent_blue: [u8; 3],
        accent_green: [u8; 3],
    ) {
        self.draw_text(pixmap, "SYSTEM", x + 24.0, y + 36.0, 15.0, accent_blue);
        if !cfg.widgets.sysmon {
            self.draw_text(pixmap, "Deaktiviert", x + 24.0, y + 84.0, 20.0, text_dim);
            return;
        }
        let bar_w = w - 48.0;

        // CPU
        let cpu_temp = snap.sysmon.cpu_temp.map(|t| format!("  {t:.0}°C")).unwrap_or_default();
        self.draw_text(
            pixmap,
            &format!("CPU  {:.0}%{cpu_temp}", snap.sysmon.cpu_usage),
            x + 24.0,
            y + 82.0,
            24.0,
            text_main,
        );
        draw_progress_bar(pixmap, x + 24.0, y + 98.0, bar_w, 16.0, snap.sysmon.cpu_usage / 100.0, Color::from_rgba8(59, 130, 246, 255));

        // GPU
        let gpu_label = match (snap.sysmon.gpu_usage, snap.sysmon.gpu_temp) {
            (Some(u), Some(t)) => format!("GPU  {u:.0}%  {t:.0}°C"),
            (None, Some(t)) => format!("GPU  {t:.0}°C"),
            _ => "GPU  --".to_string(),
        };
        let gpu_frac = snap.sysmon.gpu_usage.unwrap_or(0.0) / 100.0;
        self.draw_text(pixmap, &gpu_label, x + 24.0, y + 158.0, 24.0, text_main);
        draw_progress_bar(pixmap, x + 24.0, y + 174.0, bar_w, 16.0, gpu_frac, Color::from_rgba8(16, 185, 129, 255));

        // RAM
        self.draw_text(
            pixmap,
            &format!("RAM  {:.1} / {:.0} GB", snap.sysmon.ram_used_gb, snap.sysmon.ram_total_gb),
            x + 24.0,
            y + 234.0,
            22.0,
            text_main,
        );
        draw_progress_bar(pixmap, x + 24.0, y + 250.0, bar_w, 16.0, snap.sysmon.ram_percent / 100.0, Color::from_rgba8(168, 85, 247, 255));

        // Network
        let net = format!(
            "DL {}   UL {}",
            format_rate(snap.sysmon.net_down_kbps),
            format_rate(snap.sysmon.net_up_kbps)
        );
        self.draw_text(pixmap, &net, x + 24.0, y + 312.0, 18.0, accent_green);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_bambu(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        _h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        text_main: [u8; 3],
        text_dim: [u8; 3],
        accent_green: [u8; 3],
        accent_amber: [u8; 3],
        accent_red: [u8; 3],
    ) {
        let b = &snap.bambulab;
        let header = if cfg.bambulab.printer_name.is_empty() {
            "BAMBU LAB X2D"
        } else {
            &cfg.bambulab.printer_name
        };
        self.draw_text(pixmap, &header.to_uppercase(), x + 24.0, y + 36.0, 15.0, accent_green);

        if !cfg.widgets.bambulab || !cfg.bambulab.enabled {
            self.draw_text(pixmap, "Plugin aus", x + 24.0, y + 92.0, 26.0, text_dim);
            self.draw_text(pixmap, "In den Einstellungen", x + 24.0, y + 130.0, 18.0, text_dim);
            self.draw_text(pixmap, "IP, Serial & Access Code", x + 24.0, y + 156.0, 18.0, text_dim);
            self.draw_text(pixmap, "eingeben.", x + 24.0, y + 182.0, 18.0, text_dim);
            return;
        }

        let state_col = match b.gcode_state.as_str() {
            "RUNNING" => accent_green,
            "PAUSE" | "PREPARE" => accent_amber,
            "FAILED" => accent_red,
            "FINISH" => [96, 165, 250],
            _ => text_dim,
        };
        self.draw_text(pixmap, b.status_label_de(), x + 24.0, y + 84.0, 34.0, state_col);

        let pct = format!("{}%", b.mc_percent);
        self.draw_text(pixmap, &pct, x + w - 110.0, y + 84.0, 34.0, text_main);

        draw_progress_bar(
            pixmap,
            x + 24.0,
            y + 106.0,
            w - 48.0,
            18.0,
            b.mc_percent as f32 / 100.0,
            Color::from_rgba8(state_col[0], state_col[1], state_col[2], 255),
        );

        let job = if b.subtask_name.is_empty() {
            "Kein aktiver Druck".to_string()
        } else {
            truncate(&b.subtask_name, 30)
        };
        self.draw_text(pixmap, &job, x + 24.0, y + 158.0, 19.0, text_main);

        let meta = format!(
            "Layer {}/{}   •   Rest: {}",
            b.layer_num,
            b.total_layer_num,
            b.format_remaining()
        );
        self.draw_text(pixmap, &meta, x + 24.0, y + 194.0, 18.0, text_dim);

        let nozzle = if let Some(n2) = b.nozzle_temp_2 {
            format!("Nozzle {:.0}° / {:.0}°C", b.nozzle_temp, n2)
        } else {
            format!("Nozzle {:.0}° / {:.0}°C", b.nozzle_temp, b.nozzle_target)
        };
        self.draw_text(pixmap, &nozzle, x + 24.0, y + 246.0, 20.0, text_main);

        let bed_ch = if let Some(ch) = b.chamber_temp {
            format!("Bett {:.0}°C   •   Kammer {:.0}°C", b.bed_temp, ch)
        } else {
            format!("Bett {:.0}° / {:.0}°C", b.bed_temp, b.bed_target)
        };
        self.draw_text(pixmap, &bed_ch, x + 24.0, y + 278.0, 18.0, text_dim);

        if let Some(ams) = &b.ams_active_tray {
            self.draw_text(pixmap, ams, x + 24.0, y + 314.0, 17.0, accent_green);
        } else if !b.connected {
            let err = b.last_error.as_deref().unwrap_or("Verbinde...");
            self.draw_text(pixmap, &truncate(err, 36), x + 24.0, y + 314.0, 15.0, accent_amber);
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
        enc.set_sampling_factor(SamplingFactor::F_2_2); // Baseline 4:2:0 (matches logoCrossD69.jpg)
        enc.encode(rgb.as_raw(), w, h, ColorType::Rgb)
            .context("JPEG 4:2:0 encoding failed")?;
        Ok((jpeg_bytes, w, h))
    }

    fn draw_text(&self, pixmap: &mut Pixmap, text: &str, x: f32, y_baseline: f32, size: f32, rgb: [u8; 3]) {
        let Some(font) = &self.font else { return };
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

fn fill_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Color) {
    let Some(rect) = Rect::from_xywh(x, y, w, h) else { return };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
}

fn fill_rounded_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
    let Some(path) = rounded_rect_path(x, y, w, h, r) else { return };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

fn draw_card(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, fill: Color, border: Color) {
    fill_rounded_rect(pixmap, x, y, w, h, r, border);
    fill_rounded_rect(pixmap, x + 1.5, y + 1.5, w - 3.0, h - 3.0, (r - 1.5).max(1.0), fill);
}

fn draw_progress_bar(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, frac: f32, fill: Color) {
    fill_rounded_rect(pixmap, x, y, w, h, h * 0.5, Color::from_rgba8(30, 41, 59, 230));
    let fw = (w * frac.clamp(0.0, 1.0)).max(0.0);
    if fw > 2.0 {
        fill_rounded_rect(pixmap, x, y, fw, h, h * 0.5, fill);
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = 0.552_284_8 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn draw_carousel_dots(pixmap: &mut Pixmap, w: f32, h: f32, active: usize, total: usize) {
    let spacing = 18.0;
    let total_w = (total.saturating_sub(1) as f32) * spacing;
    let start_x = (w - total_w) * 0.5;
    let cy = h - 12.0;
    for i in 0..total {
        let is_active = i == active % total;
        let r = if is_active { 5.5 } else { 3.5 };
        let col = if is_active {
            Color::from_rgba8(96, 165, 250, 255)
        } else {
            Color::from_rgba8(148, 163, 184, 130)
        };
        fill_rounded_rect(pixmap, start_x + (i as f32) * spacing - r, cy - r, r * 2.0, r * 2.0, r, col);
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

fn load_system_font() -> Option<FontArc> {
    let candidates: &[&str] = &[
        // Windows
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\calibri.ttf",
        // macOS
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/Library/Fonts/Arial.ttf",
        // Linux fallback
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
