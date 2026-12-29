use crate::config::{AppConfig, DashboardPage, DashboardView, Orientation, WidgetInstance, WidgetKind};
use crate::editor;
use crate::i18n;
use crate::plugins::sysmon::format_rate;
use crate::plugins::wow::{format_gold, format_gold_delta};
use crate::plugins::DashboardSnapshot;
use crate::themes::{
    resolve_active_style, BarStyle, ClockFont, FrameStyle, IndicatorStyle, ThemeStyle,
};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use anyhow::{Context, Result};
use image::{DynamicImage, RgbaImage};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::sync::Arc;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap, Point,
    RadialGradient, Rect, Shader, SpreadMode, Stroke, Transform,
};

thread_local! {
    static RENDER_DPI: Cell<f32> = const { Cell::new(1.0) };
}

fn current_dpi() -> f32 {
    RENDER_DPI.with(|c| c.get())
}

fn render_transform() -> Transform {
    let d = current_dpi();
    if (d - 1.0).abs() < 0.001 {
        Transform::identity()
    } else {
        Transform::from_scale(d, d)
    }
}

fn resolution_dpi(w: u32, h: u32) -> f32 {
    ((w.max(h) as f32 / 1280.0).min(w.min(h) as f32 / 720.0)).clamp(1.0, 3.0)
}

struct DpiGuard(f32);
impl DpiGuard {
    fn set(dpi: f32) -> Self {
        let prev = RENDER_DPI.with(|c| c.replace(dpi));
        Self(prev)
    }
}
impl Drop for DpiGuard {
    fn drop(&mut self) {
        RENDER_DPI.with(|c| c.set(self.0));
    }
}

const EMBEDDED_SANS: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk.ttf");
const EMBEDDED_MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono.ttf");
const EMBEDDED_RYZONE: &[u8] = include_bytes!("../assets/fonts/Teko-Bold.ttf");
const EMBEDDED_INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
const EMBEDDED_LIQUID: &[u8] = include_bytes!("../assets/fonts/Audiowide-Regular.ttf");
const EMBEDDED_BOLD: &[u8] = include_bytes!("../assets/fonts/ArchivoBlack.ttf");

// Fallback default constants for legacy single-view methods
const PANEL_TINT: [u8; 4] = [13, 15, 18, 224];
const GRID_LINE: [u8; 4] = [31, 36, 44, 255];
const TICK_MARK: [u8; 4] = [66, 76, 90, 255];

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
    Inter,
    Mono,
    RyzoneDisplay,
    LiquidChrome,
    BoldDisplay,
}

fn clock_font_for(theme: &ThemeStyle) -> FontKind {
    match theme.clock_font {
        ClockFont::Mono => FontKind::Mono,
        ClockFont::RyzoneDisplay => FontKind::RyzoneDisplay,
        ClockFont::LiquidChrome => FontKind::LiquidChrome,
        ClockFont::BoldMinimal => FontKind::BoldDisplay,
    }
}

fn primary_font_for(theme: &ThemeStyle) -> FontKind {
    if theme.body_bold {
        FontKind::BoldDisplay
    } else if theme.frame_style == FrameStyle::RyzoneHex {
        FontKind::Inter
    } else {
        FontKind::Sans
    }
}

fn value_font_for(theme: &ThemeStyle) -> FontKind {
    if theme.body_bold {
        FontKind::BoldDisplay
    } else if theme.frame_style == FrameStyle::RyzoneHex {
        FontKind::Inter
    } else {
        FontKind::Mono
    }
}

struct CachedBackdrop {
    key: (u32, u32, [u8; 3], FrameStyle),
    rgba: Vec<u8>,
}

pub struct DashboardRenderer {
    sans: Option<FontArc>,
    inter: Option<FontArc>,
    mono: Option<FontArc>,
    ryzone: Option<FontArc>,
    liquid: Option<FontArc>,
    bold: Option<FontArc>,
    backdrop_cache: RefCell<Option<CachedBackdrop>>,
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
        let inter = FontArc::try_from_slice(EMBEDDED_INTER)
            .ok()
            .or_else(|| sans.clone());
        let mono = FontArc::try_from_slice(EMBEDDED_MONO)
            .ok()
            .or_else(|| sans.clone());
        let ryzone = FontArc::try_from_slice(EMBEDDED_RYZONE)
            .ok()
            .or_else(|| mono.clone());
        let liquid = FontArc::try_from_slice(EMBEDDED_LIQUID)
            .ok()
            .or_else(|| mono.clone());
        let bold = FontArc::try_from_slice(EMBEDDED_BOLD)
            .ok()
            .or_else(|| sans.clone());
        if sans.is_none() {
            tracing::warn!("No font available; text will be omitted");
        }
        Self {
            sans,
            inter,
            mono,
            ryzone,
            liquid,
            bold,
            backdrop_cache: RefCell::new(None),
        }
    }

    /// Render a dashboard page (prebuilt or custom) using its dynamic widget grid layout.
    pub fn render_page(
        &self,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        bg_frame: Option<&RgbaImage>,
        page: &DashboardPage,
        widget_frames: &HashMap<u64, Arc<RgbaImage>>,
        carousel_indicator: Option<(usize, usize)>,
    ) -> RgbaImage {
        self.render_page_animated(cfg, snap, bg_frame, page, widget_frames, carousel_indicator, 0.0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_page_animated(
        &self,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        bg_frame: Option<&RgbaImage>,
        page: &DashboardPage,
        widget_frames: &HashMap<u64, Arc<RgbaImage>>,
        carousel_indicator: Option<(usize, usize)>,
        anim_phase: f32,
    ) -> RgbaImage {
        let theme = resolve_active_style(cfg);
        self.render_page_with_theme(
            cfg,
            snap,
            bg_frame,
            page,
            widget_frames,
            carousel_indicator,
            &theme,
            anim_phase,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_page_with_theme(
        &self,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        bg_frame: Option<&RgbaImage>,
        page: &DashboardPage,
        widget_frames: &HashMap<u64, Arc<RgbaImage>>,
        carousel_indicator: Option<(usize, usize)>,
        theme: &ThemeStyle,
        anim_phase: f32,
    ) -> RgbaImage {
        let (w, h) = cfg.device.canvas_size();
        let mut pixmap = Pixmap::new(w, h).expect("valid pixmap size");

        if let Some(bg) = bg_frame {
            if bg.width() == w && bg.height() == h {
                pixmap.data_mut().copy_from_slice(bg.as_raw());
            }
            // Keep theme GIFs vibrant (lower dim scrim when using built-in theme GIF without custom user dim)
            let dim = if cfg.background.image_path.is_some() {
                cfg.background.dim_opacity.clamp(0.0, 0.95)
            } else {
                0.22
            };
            let alpha = (dim * 255.0) as u8;
            fill_rect(
                &mut pixmap,
                0.0,
                0.0,
                w as f32,
                h as f32,
                Color::from_rgba8(theme.void_bg[0], theme.void_bg[1], theme.void_bg[2], alpha),
            );
        } else {
            let cache_key = (w, h, theme.void_bg, theme.frame_style);
            let mut cache = self.backdrop_cache.borrow_mut();
            let hit = cache.as_ref().map_or(false, |c| c.key == cache_key);
            if !hit {
                let mut bg_pm = Pixmap::new(w, h).expect("valid pixmap size");
                fill_rect(&mut bg_pm, 0.0, 0.0, w as f32, h as f32, rgb_solid(theme.void_bg));
                if theme.frame_style == FrameStyle::RyzoneHex {
                    draw_ryzone_cd_backdrop(&mut bg_pm, w as f32, h as f32);
                }
                *cache = Some(CachedBackdrop {
                    key: cache_key,
                    rgba: bg_pm.take(),
                });
            }
            if let Some(ref cached) = *cache {
                pixmap.data_mut().copy_from_slice(&cached.rgba);
            }
        }

        let dpi = resolution_dpi(w, h);
        let _dpi_guard = DpiGuard::set(dpi);
        let lw = (w as f32 / dpi).round().max(1.0) as u32;
        let lh = (h as f32 / dpi).round().max(1.0) as u32;

        if bg_frame.is_none()
            && matches!(
                theme.frame_style,
                FrameStyle::ReticleHairline | FrameStyle::BrutalistRule
            )
        {
            draw_themed_frame(
                &mut pixmap,
                10.0,
                10.0,
                lw as f32 - 20.0,
                lh as f32 - 20.0,
                theme,
                false,
                anim_phase,
                0,
            );
        }

        self.render_widget_list(
            &mut pixmap,
            lw,
            lh,
            cfg,
            snap,
            page.widgets_for(cfg.device.orientation),
            widget_frames,
            theme,
            anim_phase,
        );

        if let Some((idx, total)) = carousel_indicator {
            if total > 1 {
                draw_carousel_ticks_themed(&mut pixmap, lw as f32, lh as f32, idx, total, theme);
            }
        }

        RgbaImage::from_raw(w, h, pixmap.take()).expect("rgba buffer size matches")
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
        let theme = resolve_active_style(cfg);
        let (w, h) = cfg.device.canvas_size();
        let mut pixmap = Pixmap::new(w, h).expect("valid pixmap size");

        // 1. Background: themed canvas or custom image/GIF with dim scrim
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
                Color::from_rgba8(theme.void_bg[0], theme.void_bg[1], theme.void_bg[2], alpha),
            );
        } else {
            fill_rect(
                &mut pixmap,
                0.0,
                0.0,
                w as f32,
                h as f32,
                rgb_solid(theme.void_bg),
            );
            draw_themed_frame(
                &mut pixmap,
                10.0,
                10.0,
                w as f32 - 20.0,
                h as f32 - 20.0,
                &theme,
                false,
                0.0,
                0,
            );
        }

        match view {
            DashboardView::Overview => self.render_overview(&mut pixmap, w, h, cfg, snap, &theme),
            DashboardView::BigClock => self.render_big_clock(&mut pixmap, w, h, cfg, snap),
            DashboardView::BigSysmon => self.render_big_sysmon(&mut pixmap, w, h, cfg, snap),
            DashboardView::BigBambu => self.render_big_bambu(&mut pixmap, w, h, cfg, snap),
            DashboardView::BigMedia => self.render_big_media(&mut pixmap, w, h, cfg, snap),
            DashboardView::BigWow => self.render_big_wow(&mut pixmap, w, h, cfg, snap),
        }

        if let Some((idx, total)) = carousel_indicator {
            if total > 1 {
                draw_carousel_ticks_themed(&mut pixmap, w as f32, h as f32, idx, total, &theme);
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
        theme: &ThemeStyle,
    ) {
        let empty_frames = HashMap::new();
        let widgets = cfg.editor.active_page().widgets_for(cfg.device.orientation);
        self.render_widget_list(pixmap, w, h, cfg, snap, widgets, &empty_frames, theme, 0.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn render_widget_list(
        &self,
        pixmap: &mut Pixmap,
        w: u32,
        h: u32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        widgets: &[WidgetInstance],
        widget_frames: &HashMap<u64, Arc<RgbaImage>>,
        theme: &ThemeStyle,
        anim_phase: f32,
    ) {
        let m = if theme.frame_style == FrameStyle::MinimalFlat || w <= 600 || h <= 360 {
            4.0
        } else {
            10.0
        };
        let inner_w = w as f32 - m * 2.0;
        let inner_h = h as f32 - m * 2.0;
        let has_bg = cfg.background.image_path.is_some();
        let (cols, rows) = editor::grid_dims(cfg.device.orientation);
        let cell_w = inner_w / cols as f32;
        let cell_h = inner_h / rows as f32;

        if widgets.is_empty() {
            let lang = cfg.general.language;
            let hint = i18n::t(lang, "editor.empty_canvas");
            let tw = self.measure_text(FontKind::Sans, &hint, 22.0);
            self.draw_text(
                pixmap,
                FontKind::Sans,
                &hint,
                ((w as f32) - tw) * 0.5,
                (h as f32) * 0.5,
                22.0,
                theme.text_muted,
            );
            return;
        }

        let half_gap = (theme.cell_gap.clamp(0.0, 12.0)) * 0.5;
        let always_fill_panel = matches!(
            theme.frame_style,
            FrameStyle::SoftCard
                | FrameStyle::DoubleBezel
                | FrameStyle::BrutalistRule
                | FrameStyle::RyzoneHex
                | FrameStyle::LiquidChrome
        );

        for (slot_idx, inst) in widgets.iter().enumerate() {
            let wx = m + inst.x as f32 * cell_w + half_gap;
            let wy = m + inst.y as f32 * cell_h + half_gap;
            let ww = (inst.w as f32 * cell_w - half_gap * 2.0).max(20.0);
            let wh = (inst.h as f32 * cell_h - half_gap * 2.0).max(20.0);

            if (has_bg || always_fill_panel) && inst.kind != WidgetKind::Image {
                draw_themed_panel_fill(pixmap, wx, wy, ww, wh, theme, anim_phase, slot_idx);
            }

            match inst.kind {
                WidgetKind::Clock => {
                    self.draw_widget_clock(pixmap, wx, wy, ww, wh, cfg, snap, inst, theme)
                }
                WidgetKind::Weather => {
                    self.draw_widget_weather(pixmap, wx, wy, ww, wh, cfg, snap, theme)
                }
                WidgetKind::Sysmon => {
                    self.draw_widget_sysmon(pixmap, wx, wy, ww, wh, cfg, snap, inst, theme)
                }
                WidgetKind::Media => {
                    self.draw_widget_media(pixmap, wx, wy, ww, wh, cfg, snap, inst, theme)
                }
                WidgetKind::Image => self.draw_widget_image(
                    pixmap,
                    wx,
                    wy,
                    ww,
                    wh,
                    cfg,
                    inst,
                    widget_frames.get(&inst.id).map(|f| f.as_ref()),
                    theme,
                ),
                WidgetKind::BambuLab => {
                    self.draw_widget_bambu(pixmap, wx, wy, ww, wh, cfg, snap, theme)
                }
                WidgetKind::Wow => {
                    self.draw_widget_wow(pixmap, wx, wy, ww, wh, cfg, snap, theme)
                }
            }

            draw_themed_frame(pixmap, wx, wy, ww, wh, theme, true, anim_phase, slot_idx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_widget_image(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cfg: &AppConfig,
        inst: &WidgetInstance,
        frame: Option<&RgbaImage>,
        theme: &ThemeStyle,
    ) {
        if let Some(img) = frame {
            let dpi = current_dpi();
            let dst_x = ((x * dpi).round() as i32) + 1;
            let dst_y = ((y * dpi).round() as i32) + 1;
            let max_w = (((w * dpi).round() as i32) - 2).max(0);
            let max_h = (((h * dpi).round() as i32) - 2).max(0);
            let pw = pixmap.width() as i32;
            let ph = pixmap.height() as i32;
            let data = pixmap.data_mut();
            let src = img.as_raw();
            let sw = img.width() as i32;
            let sh = img.height() as i32;
            let copy_w = sw.min(max_w);
            let copy_h = sh.min(max_h);

            for row in 0..copy_h {
                let py = dst_y + row;
                if py < 0 || py >= ph {
                    continue;
                }
                for col in 0..copy_w {
                    let px = dst_x + col;
                    if px < 0 || px >= pw {
                        continue;
                    }
                    let si = ((row * sw + col) * 4) as usize;
                    let di = ((py * pw + px) * 4) as usize;
                    let a = src[si + 3] as f32 / 255.0;
                    if a >= 0.99 {
                        data[di] = src[si];
                        data[di + 1] = src[si + 1];
                        data[di + 2] = src[si + 2];
                        data[di + 3] = 255;
                    } else if a > 0.0 {
                        let inv = 1.0 - a;
                        data[di] = (src[si] as f32 * a + data[di] as f32 * inv) as u8;
                        data[di + 1] = (src[si + 1] as f32 * a + data[di + 1] as f32 * inv) as u8;
                        data[di + 2] = (src[si + 2] as f32 * a + data[di + 2] as f32 * inv) as u8;
                        data[di + 3] = 255;
                    }
                }
            }
            return;
        }

        // Clean themed placeholder when no image/GIF is selected yet
        let lang = cfg.general.language;
        fill_rect(
            pixmap,
            x + 1.0,
            y + 1.0,
            (w - 2.0).max(1.0),
            (h - 2.0).max(1.0),
            rgb_solid(theme.trace_bg),
        );
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let iw = (w * 0.24).clamp(32.0, 72.0);
        let ih = (iw * 0.62).clamp(20.0, 44.0);
        let ix = cx - iw * 0.5;
        let iy = cy - ih * 0.5 - 12.0;
        draw_themed_frame(pixmap, ix, iy, iw, ih, theme, false, 0.0, 0);
        let mut pb = PathBuilder::new();
        pb.move_to(ix + 5.0, iy + ih - 5.0);
        pb.line_to(ix + iw * 0.38, iy + ih * 0.36);
        pb.line_to(ix + iw * 0.62, iy + ih * 0.66);
        pb.line_to(ix + iw * 0.78, iy + ih * 0.44);
        pb.line_to(ix + iw - 5.0, iy + ih - 5.0);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(rgb_solid(theme.tick_mark));
            paint.anti_alias = true;
            let stroke = Stroke { width: 1.5, ..Default::default() };
            pixmap.stroke_path(&path, &paint, &stroke, render_transform(), None);
        }

        let label = if inst.image_path.is_some() {
            i18n::t(lang, "canvas.image_missing")
        } else {
            i18n::t(lang, "canvas.image_placeholder")
        };
        let tw = self.measure_text(FontKind::Mono, &label, 14.0);
        self.draw_text(
            pixmap,
            FontKind::Mono,
            &label,
            cx - tw * 0.5,
            iy + ih + 24.0,
            14.0,
            theme.text_muted,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_widget_clock(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        inst: &WidgetInstance,
        theme: &ThemeStyle,
    ) {
        let lang = cfg.general.language;
        let ps = theme.padding_scale.clamp(0.42, 1.30);
        let fs = theme.font_scale.clamp(0.85, 1.35);
        let base_pad = if w < 220.0 || h < 110.0 {
            8.0
        } else if w < 360.0 || h < 130.0 {
            16.0
        } else {
            24.0
        };
        let pad = (base_pad * ps).max(6.0);
        let px = x + pad;
        let inner_w = (w - pad * 2.0).max(40.0);
        let clk_font = clock_font_for(theme);
        let body_font = primary_font_for(theme);

        let show_hdr = h >= 140.0 && w >= 220.0 && theme.frame_style != FrameStyle::MinimalFlat;
        if show_hdr {
            draw_themed_indicator(pixmap, px, y + pad, theme.accent, theme);
            self.draw_text(
                pixmap,
                body_font,
                &i18n::t(lang, "canvas.clock_header"),
                px + 16.0,
                y + pad + 10.0,
                (14.0 * fs).min(18.0),
                theme.text_muted,
            );
        }

        // Measure exact width at reference size 100 so custom fonts (Teko / Audiowide / ArchivoBlack) never clip!
        let ref_w = self.measure_text(clk_font, &snap.clock.time_str, 100.0).max(120.0);
        let sec_reserve = if inst.show_seconds && w >= 260.0 { 0.77 } else { 0.96 };
        let max_by_w = (inner_w * sec_reserve) / (ref_w / 100.0);
        let h_factor = if theme.clock_font == ClockFont::RyzoneDisplay {
            // Teko Bold is condensed with shorter cap height — scale taller for monolithic Brandbook impact
            if h >= 150.0 { 0.64 } else { 0.82 }
        } else if theme.frame_style == FrameStyle::MinimalFlat {
            0.60
        } else if h >= 150.0 {
            0.46
        } else {
            0.64
        };
        let max_by_h = h * h_factor;
        let time_size = (max_by_w.min(max_by_h) * (if theme.frame_style == FrameStyle::MinimalFlat { 1.06 } else { 1.0 }))
            .min(max_by_w)
            .clamp(22.0, 210.0);

        let time_y = if theme.clock_font == ClockFont::RyzoneDisplay && h >= 150.0 {
            y + h * 0.56 + time_size * 0.14
        } else if theme.frame_style == FrameStyle::MinimalFlat && h >= 150.0 {
            y + h * 0.50 + time_size * 0.22
        } else if h >= 150.0 {
            y + h * 0.52 + time_size * 0.14
        } else {
            y + h * 0.5 + time_size * 0.34
        };

        // Subtle metallic drop-shadow for Liquid Metal sculpted clock
        if theme.clock_font == ClockFont::LiquidChrome {
            self.draw_text(
                pixmap,
                clk_font,
                &snap.clock.time_str,
                px,
                time_y + 3.0,
                time_size,
                [8, 12, 18],
            );
        }

        self.draw_text(
            pixmap,
            clk_font,
            &snap.clock.time_str,
            px - 2.0,
            time_y,
            time_size,
            theme.text_primary,
        );

        if inst.show_seconds && w >= 260.0 {
            let sec_x = px + self.measure_text(clk_font, &snap.clock.time_str, time_size) + 8.0;
            let sec_size = (time_size * 0.34).clamp(18.0, 56.0);
            if sec_x + self.measure_text(clk_font, ":00", sec_size) <= x + w - pad + 4.0 {
                self.draw_text(
                    pixmap,
                    clk_font,
                    &format!(":{}", snap.clock.seconds_str),
                    sec_x,
                    time_y - 2.0,
                    sec_size,
                    theme.accent,
                );
            }
        }

        if h >= 155.0 {
            let date_size = ((h * 0.095).min(w * 0.055) * fs).clamp(16.0, 32.0);
            self.draw_text(
                pixmap,
                body_font,
                &truncate(&snap.clock.date_line(lang), ((inner_w / (date_size * 0.58)) as usize).max(10)),
                px,
                (time_y + date_size + 14.0).min(y + h - pad),
                date_size,
                theme.text_secondary,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_widget_weather(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        theme: &ThemeStyle,
    ) {
        let lang = cfg.general.language;
        let ps = theme.padding_scale.clamp(0.42, 1.30);
        let fs = theme.font_scale.clamp(0.85, 1.35);
        let pad = ((if h < 140.0 { 16.0 } else { 24.0 }) * ps).max(8.0);
        let px = x + pad;
        let inner_w = (w - pad * 2.0).max(60.0);
        let body_font = primary_font_for(theme);
        let val_font = value_font_for(theme);

        let temp = snap
            .weather
            .temperature_c
            .map(|t| format!("{t:.1}°"))
            .unwrap_or_else(|| "--°".to_string());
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
        let cond = snap.weather.condition_label(lang);

        if h <= 145.0 {
            self.draw_text(
                pixmap,
                body_font,
                &truncate(&snap.weather.city.to_uppercase(), 20),
                px,
                y + pad + (12.0 * fs).min(16.0),
                (13.0 * fs).min(17.0),
                theme.text_muted,
            );
            let is_ryzone = theme.frame_style == FrameStyle::RyzoneHex;
            let temp_font = if is_ryzone { FontKind::RyzoneDisplay } else { val_font };
            let temp_size = if is_ryzone {
                ((h * 0.62).min(w * 0.20) * fs).clamp(44.0, 86.0)
            } else {
                ((h * 0.44).min(w * 0.14) * fs).clamp(32.0, 66.0)
            };
            let bottom_inset = if theme.frame_style == FrameStyle::MinimalFlat {
                pad + 7.0
            } else {
                pad + 2.0
            };
            self.draw_text(
                pixmap,
                temp_font,
                &temp,
                px - 2.0,
                y + h - bottom_inset,
                temp_size,
                theme.text_primary,
            );
            self.draw_text_right(
                pixmap,
                body_font,
                &truncate(&cond, 16),
                px + inner_w,
                y + h * 0.46,
                (19.0 * fs).min(24.0),
                theme.accent,
            );
            if w >= 290.0 {
                self.draw_text_right(
                    pixmap,
                    FontKind::Mono,
                    &extra,
                    px + inner_w,
                    y + h - bottom_inset,
                    (14.0 * fs).min(17.0),
                    theme.text_secondary,
                );
            }
        } else {
            if theme.frame_style != FrameStyle::MinimalFlat {
                draw_themed_indicator(pixmap, px, y + pad, theme.accent, theme);
            }
            let title_x = if theme.frame_style == FrameStyle::MinimalFlat { px } else { px + 16.0 };
            self.draw_text(
                pixmap,
                body_font,
                &truncate(&snap.weather.city.to_uppercase(), 22),
                title_x,
                y + pad + 12.0,
                (15.0 * fs).min(19.0),
                theme.text_muted,
            );
            let temp_size = ((h * 0.34).min(inner_w * 0.28) * fs).clamp(44.0, 124.0);
            let temp_y = y + h * 0.48 + temp_size * 0.16;
            self.draw_text(pixmap, val_font, &temp, px - 2.0, temp_y, temp_size, theme.text_primary);
            self.draw_text(
                pixmap,
                body_font,
                &truncate(&cond, 18),
                px,
                (temp_y + 42.0).min(y + h - 50.0),
                ((h * 0.11) * fs).clamp(20.0, 36.0),
                theme.accent,
            );
            draw_hline(pixmap, px, y + h - 40.0, inner_w, rgb_solid(theme.grid_line));
            self.draw_text(
                pixmap,
                FontKind::Mono,
                &extra,
                px,
                y + h - pad,
                (16.0 * fs).min(20.0),
                theme.text_secondary,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_widget_sysmon(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        inst: &WidgetInstance,
        theme: &ThemeStyle,
    ) {
        let lang = cfg.general.language;
        let ps = theme.padding_scale.clamp(0.42, 1.30);
        let fs = theme.font_scale.clamp(0.85, 1.35);
        let pad = ((if w < 220.0 { 8.0 } else if w < 360.0 { 16.0 } else { 24.0 }) * ps).max(6.0);
        let px = x + pad;
        let bw = (w - pad * 2.0).max(50.0);
        let segs = ((bw / 15.0) as usize).clamp(8, 36);
        let body_font = primary_font_for(theme);
        let val_font = value_font_for(theme);

        if theme.frame_style != FrameStyle::MinimalFlat {
            draw_themed_indicator(pixmap, px, y + pad, theme.accent, theme);
        }
        let hdr_x = if theme.frame_style == FrameStyle::MinimalFlat { px } else { px + 16.0 };
        self.draw_text(
            pixmap,
            body_font,
            &i18n::t(lang, "canvas.system_header"),
            hdr_x,
            y + pad + 12.0,
            (14.0 * fs).min(18.0),
            theme.text_muted,
        );

        let show_trace = inst.show_trace && h >= 295.0 && theme.frame_style != FrameStyle::MinimalFlat;
        let show_net = h >= 250.0;
        let footer_h = if show_net { (48.0 * ps).max(36.0) } else { 10.0 };
        let trace_h = if show_trace { 46.0 } else { 0.0 };
        let usable_top = y + pad + (30.0 * ps).max(22.0);
        let usable_h = (h - (usable_top - y) - footer_h - trace_h).max(110.0);
        let row_step = usable_h / 3.0;
        let bar_h = (row_step * (if theme.body_bold { 0.30 } else { 0.28 })).clamp(10.0, 22.0);
        let lbl_size = ((if w < 220.0 { 11.0 } else if w < 350.0 { 15.0 } else { 18.0 }) * fs).min(24.0);
        let val_size = ((if w < 220.0 { 12.0 } else if w < 350.0 { 17.0 } else { 21.0 }) * fs).min(27.0);

        // Row 1: CPU
        let r1 = usable_top + (18.0 * fs).min(24.0);
        self.draw_text(pixmap, body_font, "CPU", px, r1, lbl_size, theme.text_secondary);
        let cpu_val = match snap.sysmon.cpu_temp {
            Some(t) if w >= 320.0 => format!("{:.0}%  {t:.0}°C", snap.sysmon.cpu_usage),
            _ => format!("{:.0}%", snap.sysmon.cpu_usage),
        };
        self.draw_text_right(pixmap, val_font, &cpu_val, px + bw, r1, val_size, theme.text_primary);
        draw_themed_bar(
            pixmap,
            px,
            r1 + 9.0,
            bw,
            bar_h,
            segs,
            snap.sysmon.cpu_usage / 100.0,
            themed_load_color(snap.sysmon.cpu_usage, theme),
            theme,
        );

        let mut offset_after_cpu = 0.0;
        if show_trace {
            draw_themed_cpu_trace(
                pixmap,
                px,
                r1 + 9.0 + bar_h + 10.0,
                bw,
                trace_h - 12.0,
                &snap.sysmon.cpu_history,
                theme,
            );
            offset_after_cpu = trace_h;
        }

        // Row 2: GPU
        let r2 = r1 + row_step + offset_after_cpu;
        self.draw_text(pixmap, body_font, "GPU", px, r2, lbl_size, theme.text_secondary);
        let gpu_val = match (snap.sysmon.gpu_usage, snap.sysmon.gpu_temp) {
            (Some(u), Some(t)) if w >= 320.0 => format!("{u:.0}%  {t:.0}°C"),
            (Some(u), _) => format!("{u:.0}%"),
            (None, Some(t)) => format!("{t:.0}°C"),
            _ => "--".to_string(),
        };
        self.draw_text_right(pixmap, val_font, &gpu_val, px + bw, r2, val_size, theme.text_primary);
        draw_themed_bar(
            pixmap,
            px,
            r2 + 9.0,
            bw,
            bar_h,
            segs,
            snap.sysmon.gpu_usage.unwrap_or(0.0) / 100.0,
            themed_load_color(snap.sysmon.gpu_usage.unwrap_or(0.0), theme),
            theme,
        );

        // Row 3: RAM
        let r3 = r2 + row_step;
        self.draw_text(pixmap, body_font, "RAM", px, r3, lbl_size, theme.text_secondary);
        let ram_val = if w >= 340.0 {
            format!("{:.1}/{:.0} GB", snap.sysmon.ram_used_gb, snap.sysmon.ram_total_gb)
        } else {
            format!("{:.0}%", snap.sysmon.ram_percent)
        };
        self.draw_text_right(pixmap, val_font, &ram_val, px + bw, r3, (val_size - 1.0).max(16.0), theme.text_primary);
        draw_themed_bar(
            pixmap,
            px,
            r3 + 9.0,
            bw,
            bar_h,
            segs,
            snap.sysmon.ram_percent / 100.0,
            themed_load_color(snap.sysmon.ram_percent, theme),
            theme,
        );

        if show_net {
            let net_y = y + h - pad.max(12.0);
            draw_hline(pixmap, px, net_y - 24.0, bw, rgb_solid(theme.grid_line));
            let net_size = ((if w < 350.0 { 14.0 } else { 17.0 }) * fs).min(21.0);
            self.draw_text(
                pixmap,
                val_font,
                &format!("DL {}", format_rate(snap.sysmon.net_down_kbps)),
                px,
                net_y,
                net_size,
                theme.accent,
            );
            self.draw_text_right(
                pixmap,
                val_font,
                &format!("UL {}", format_rate(snap.sysmon.net_up_kbps)),
                px + bw,
                net_y,
                net_size,
                theme.accent_secondary,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_widget_media(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        inst: &WidgetInstance,
        theme: &ThemeStyle,
    ) {
        let lang = cfg.general.language;
        let ps = theme.padding_scale.clamp(0.42, 1.30);
        let fs = theme.font_scale.clamp(0.85, 1.35);
        let body_font = primary_font_for(theme);
        let play_col = if snap.media.is_playing {
            theme.accent
        } else {
            theme.text_muted
        };
        let pad = ((if h <= 130.0 { 18.0 } else { 24.0 }) * ps).max(10.0);
        let px = x + pad;

        if h <= 145.0 || inst.compact {
            let cy = y + h * 0.5;
            let glyph_sz = (16.0 * fs).min(22.0);
            draw_media_glyph(pixmap, px, cy - glyph_sz * 0.5, glyph_sz, snap.media.is_playing, play_col);
            let mut text_x = px + glyph_sz + 12.0;
            if w >= 420.0 && theme.frame_style != FrameStyle::MinimalFlat {
                let lbl = i18n::t(lang, "canvas.media_short");
                self.draw_text(pixmap, body_font, &lbl, text_x, cy + 5.0, 14.0, theme.text_muted);
                text_x += self.measure_text(body_font, &lbl, 14.0) + 18.0;
            }
            let title_sz = ((h * 0.22) * fs).clamp(18.0, 32.0);
            let max_chars = (((x + w - pad - text_x) / (title_sz * 0.58)) as usize).max(12);
            self.draw_text(
                pixmap,
                body_font,
                &truncate(&snap.media.display_line(lang), max_chars),
                text_x,
                cy + title_sz * 0.34,
                title_sz,
                theme.text_primary,
            );
        } else {
            let status_txt = if snap.media.is_playing {
                i18n::t(lang, "canvas.media_playing")
            } else {
                i18n::t(lang, "canvas.media_paused")
            };
            draw_media_glyph(pixmap, px, y + pad, 16.0, snap.media.is_playing, play_col);
            self.draw_text(pixmap, body_font, &status_txt, px + 26.0, y + pad + 13.0, (15.0 * fs).min(19.0), play_col);
            draw_hline(pixmap, px, y + pad + 28.0, (w - pad * 2.0).max(40.0), rgb_solid(theme.grid_line));

            let idle_title = i18n::t(lang, "canvas.media_idle");
            let idle_hint = i18n::t(lang, "canvas.media_hint");
            let title = if snap.media.title.is_empty() { idle_title.as_str() } else { &snap.media.title };
            let artist = if snap.media.artist.is_empty() { idle_hint.as_str() } else { &snap.media.artist };
            let t_size = ((h * 0.20).min(w * 0.08) * fs).clamp(24.0, 62.0);
            let a_size = (t_size * 0.58).clamp(16.0, 34.0);
            let max_t = (((w - pad * 2.0) / (t_size * 0.58)) as usize).max(10);
            let max_a = (((w - pad * 2.0) / (a_size * 0.58)) as usize).max(14);
            self.draw_text(pixmap, body_font, &truncate(title, max_t), px, y + h * 0.58, t_size, theme.text_primary);
            self.draw_text(pixmap, FontKind::Sans, &truncate(artist, max_a), px, y + h * 0.58 + a_size + 18.0, a_size, theme.text_secondary);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_widget_bambu(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        theme: &ThemeStyle,
    ) {
        let lang = cfg.general.language;
        let ps = theme.padding_scale.clamp(0.42, 1.30);
        let fs = theme.font_scale.clamp(0.85, 1.35);
        let pad = ((if w < 220.0 { 8.0 } else if w < 380.0 { 16.0 } else { 24.0 }) * ps).max(6.0);
        let px = x + pad;
        let bw = (w - pad * 2.0).max(50.0);
        let body_font = primary_font_for(theme);
        let val_font = value_font_for(theme);
        let header = if cfg.bambulab.printer_name.is_empty() {
            "BAMBU LAB X2D"
        } else {
            &cfg.bambulab.printer_name
        };

        if !cfg.bambulab.enabled && !cfg.general.demo_mode {
            draw_themed_indicator(pixmap, px, y + pad, theme.text_muted, theme);
            self.draw_text(pixmap, body_font, &header.to_uppercase(), px + 16.0, y + pad + 10.0, 14.0, theme.text_muted);
            self.draw_text(pixmap, body_font, &i18n::t(lang, "canvas.bambu_off"), px, y + h * 0.50, 24.0, theme.text_secondary);
            self.draw_text(pixmap, FontKind::Sans, &i18n::t(lang, "canvas.bambu_hint_1"), px, y + h * 0.50 + 32.0, 16.0, theme.text_muted);
            return;
        }

        let b = &snap.bambulab;
        let state_col = themed_bambu_state_color(&b.gcode_state, theme);
        if theme.frame_style != FrameStyle::MinimalFlat {
            draw_themed_indicator(pixmap, px, y + pad, state_col, theme);
        }
        let hdr_x = if theme.frame_style == FrameStyle::MinimalFlat { px } else { px + 16.0 };
        self.draw_text(pixmap, body_font, &header.to_uppercase(), hdr_x, y + pad + 12.0, (14.0 * fs).min(18.0), theme.text_muted);

        let is_ryzone = theme.frame_style == FrameStyle::RyzoneHex;
        let st_font = if is_ryzone { FontKind::RyzoneDisplay } else { body_font };
        let pct_font = if is_ryzone { FontKind::RyzoneDisplay } else { val_font };
        let st_scale = if is_ryzone { 1.36 } else { 1.0 };
        let st_size = ((h * 0.11).min(w * 0.10) * fs * st_scale).clamp(14.0, 62.0);
        let pct_size = (st_size * 1.12).clamp(16.0, 68.0);
        let st_y = y + pad + (24.0 * ps).max(16.0) + st_size * (if is_ryzone { 0.80 } else { 1.0 });
        self.draw_text(pixmap, st_font, &b.status_label(lang).to_uppercase(), px, st_y, st_size, state_col);
        self.draw_text_right(pixmap, pct_font, &format!("{}%", b.mc_percent), px + bw, st_y + 2.0, pct_size, theme.text_primary);

        let segs = ((bw / 15.0) as usize).clamp(12, 36);
        let bar_h = (18.0 * fs).min(24.0);
        let bar_y = st_y + (14.0 * ps).max(10.0);
        draw_themed_bar(pixmap, px, bar_y, bw, bar_h, segs, b.mc_percent as f32 / 100.0, state_col, theme);

        let job = if b.subtask_name.is_empty() {
            i18n::t(lang, "canvas.bambu_no_job")
        } else {
            truncate(&b.subtask_name, ((bw / (11.0 * fs)) as usize).max(14))
        };
        let job_y = bar_y + bar_h + (28.0 * ps).max(26.0);
        if job_y < y + h - 22.0 {
            self.draw_text(pixmap, body_font, &job, px, job_y, (19.0 * fs).min(24.0), theme.text_primary);
        }

        let l_cur = b.layer_num.to_string();
        let l_tot = b.total_layer_num.to_string();
        let rem = b.format_remaining();
        let meta = i18n::t_args(
            lang,
            "canvas.bambu_meta",
            &[("layer", &l_cur), ("total", &l_tot), ("remaining", &rem)],
        );
        let meta_y = job_y + (28.0 * fs).min(34.0);
        if meta_y < y + h - 14.0 {
            self.draw_text(pixmap, FontKind::Mono, &truncate(&meta, ((bw / (9.5 * fs)) as usize).max(16)), px, meta_y, (15.0 * fs).min(19.0), theme.text_secondary);
        }

        if h >= 285.0 {
            let therm_y = meta_y + (22.0 * ps).max(14.0);
            draw_hline(pixmap, px, therm_y, bw, rgb_solid(theme.grid_line));
            let na = format!("{:.0}", b.nozzle_temp);
            let nb = format!("{:.0}", b.nozzle_temp_2.unwrap_or(b.nozzle_target));
            let nozzle = i18n::t_args(lang, "canvas.bambu_nozzle", &[("a", &na), ("b", &nb)]);
            self.draw_text(pixmap, val_font, &nozzle, px, therm_y + (30.0 * fs).min(36.0), (18.0 * fs).min(23.0), theme.text_primary);

            let bed_s = format!("{:.0}", b.bed_temp);
            let bed_ch = if let Some(ch) = b.chamber_temp {
                let ch_s = format!("{ch:.0}");
                i18n::t_args(lang, "canvas.bambu_bed_chamber", &[("bed", &bed_s), ("chamber", &ch_s)])
            } else {
                let tgt_s = format!("{:.0}", b.bed_target);
                i18n::t_args(lang, "canvas.bambu_bed", &[("bed", &bed_s), ("target", &tgt_s)])
            };
            self.draw_text(pixmap, FontKind::Mono, &truncate(&bed_ch, ((bw / (9.2 * fs)) as usize).max(16)), px, therm_y + (60.0 * fs).min(68.0), (15.0 * fs).min(19.0), theme.text_secondary);

            if let Some(ams) = &b.ams_active_tray {
                if y + h - pad > therm_y + 74.0 {
                    self.draw_text(pixmap, val_font, ams, px, y + h - pad.max(12.0), (16.0 * fs).min(21.0), theme.accent);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_widget_wow(
        &self,
        pixmap: &mut Pixmap,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cfg: &AppConfig,
        snap: &DashboardSnapshot,
        theme: &ThemeStyle,
    ) {
        let lang = cfg.general.language;
        let pad = if w < 380.0 { 16.0 } else { 24.0 };
        let px = x + pad;
        let bw = (w - pad * 2.0).max(80.0);
        let wow = &snap.wow;

        if !cfg.wow.enabled && !cfg.general.demo_mode {
            draw_themed_indicator(pixmap, px, y + pad, theme.text_muted, theme);
            self.draw_text(pixmap, FontKind::Sans, "WOW BRIDGE", px + 16.0, y + pad + 10.0, 14.0, theme.text_muted);
            self.draw_text(pixmap, FontKind::Sans, &i18n::t(lang, "canvas.bambu_off"), px, y + h * 0.50, 24.0, theme.text_secondary);
            return;
        }

        let src_col = match wow.source {
            crate::plugins::wow::WowDataSource::LivePixel => theme.accent,
            crate::plugins::wow::WowDataSource::SavedVariables => theme.accent_secondary,
            crate::plugins::wow::WowDataSource::None => theme.text_muted,
        };
        let char_hdr = if wow.char_name.is_empty() {
            "WOW BRIDGE".to_string()
        } else if wow.level > 0 {
            format!("{}  LVL {}", wow.char_name.to_uppercase(), wow.level)
        } else {
            wow.char_name.to_uppercase()
        };
        draw_themed_indicator(pixmap, px, y + pad, src_col, theme);
        self.draw_text(pixmap, FontKind::Sans, &truncate(&char_hdr, 20), px + 16.0, y + pad + 10.0, 14.0, theme.text_secondary);
        self.draw_text_right(pixmap, FontKind::Mono, &wow.source.badge_label(lang), px + bw, y + pad + 10.0, 13.0, src_col);

        let gold_str = format_gold(wow.money_copper);
        let gold_size = (bw * 0.13).min(h * 0.20).clamp(26.0, 56.0);
        let gold_y = y + pad + 34.0 + gold_size;
        self.draw_text(pixmap, FontKind::Mono, &gold_str, px, gold_y, gold_size, theme.warning);

        let delta = wow.session_delta_copper();
        let delta_fmt = format_gold_delta(delta);
        let delta_col = if delta > 0 {
            theme.accent
        } else if delta < 0 {
            theme.danger
        } else {
            theme.text_muted
        };
        self.draw_text(
            pixmap,
            FontKind::Mono,
            &i18n::t_args(lang, "canvas.wow_session", &[("delta", &delta_fmt)]),
            px,
            gold_y + 28.0,
            17.0,
            delta_col,
        );

        if h >= 220.0 {
            let segs = ((bw / 16.0) as usize).clamp(10, 28);
            let bag_y = gold_y + 62.0;
            draw_hline(pixmap, px, bag_y - 22.0, bw, rgb_solid(theme.grid_line));
            self.draw_text(pixmap, FontKind::Sans, &i18n::t(lang, "canvas.wow_bags_short"), px, bag_y, 14.0, theme.text_muted);
            self.draw_text_right(pixmap, FontKind::Mono, &format!("{} / {}", wow.bag_free, wow.bag_total), px + bw, bag_y, 18.0, theme.text_primary);
            draw_themed_bar(pixmap, px, bag_y + 10.0, bw, 14.0, segs, wow.bag_used_frac(), theme.accent, theme);

            let dur_y = bag_y + 54.0;
            if dur_y + 24.0 <= y + h - 8.0 {
                let dur_col = if wow.durability_pct < 30 {
                    theme.danger
                } else if wow.durability_pct < 60 {
                    theme.warning
                } else {
                    theme.accent
                };
                self.draw_text(pixmap, FontKind::Sans, &i18n::t(lang, "canvas.wow_durability"), px, dur_y, 14.0, theme.text_muted);
                self.draw_text_right(pixmap, FontKind::Mono, &format!("{}%", wow.durability_pct), px + bw, dur_y, 18.0, theme.text_primary);
                draw_themed_bar(pixmap, px, dur_y + 10.0, bw, 14.0, segs, wow.durability_pct as f32 / 100.0, dur_col, theme);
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

    /// Encode canvas directly as upright JPEG (no 90° hardware rotation) for Web / MJPEG streaming.
    pub fn encode_jpeg_for_web(&self, canvas: &RgbaImage, quality: u8) -> Result<Vec<u8>> {
        let w = canvas.width() as u16;
        let h = canvas.height() as u16;
        let mut jpeg_bytes = Vec::with_capacity(64 * 1024);
        let mut enc = Encoder::new(&mut jpeg_bytes, quality.clamp(35, 95));
        enc.set_sampling_factor(SamplingFactor::F_2_2);
        enc.encode(canvas.as_raw(), w, h, ColorType::Rgba)
            .context("Web JPEG encoding failed")?;
        Ok(jpeg_bytes)
    }

    fn font_for(&self, kind: FontKind) -> Option<&FontArc> {
        match kind {
            FontKind::Sans => self.sans.as_ref(),
            FontKind::Inter => self.inter.as_ref().or(self.sans.as_ref()),
            FontKind::Mono => self.mono.as_ref().or(self.sans.as_ref()),
            FontKind::RyzoneDisplay => self.ryzone.as_ref().or(self.mono.as_ref()),
            FontKind::LiquidChrome => self.liquid.as_ref().or(self.mono.as_ref()),
            FontKind::BoldDisplay => self.bold.as_ref().or(self.sans.as_ref()),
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
        let dpi = current_dpi();
        let scale = PxScale::from(size * dpi);
        let scaled = font.as_scaled(scale);
        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        let data = pixmap.data_mut();

        let mut cursor_x = x * dpi;
        let y_px = y_baseline * dpi;
        let mut prev_id = None;
        for ch in text.chars() {
            let gid = scaled.glyph_id(ch);
            if let Some(prev) = prev_id {
                cursor_x += scaled.kern(prev, gid);
            }
            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(cursor_x, y_px));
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

fn themed_load_color(pct: f32, theme: &ThemeStyle) -> [u8; 3] {
    if pct >= 88.0 {
        theme.danger
    } else if pct >= 70.0 {
        theme.warning
    } else {
        theme.accent
    }
}

fn themed_bambu_state_color(gcode_state: &str, theme: &ThemeStyle) -> [u8; 3] {
    match gcode_state {
        "RUNNING" => theme.accent,
        "PAUSE" | "PREPARE" => theme.warning,
        "FAILED" => theme.danger,
        "FINISH" => theme.accent_secondary,
        _ => theme.text_muted,
    }
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    let r = radius.clamp(0.0, (w * 0.5).min(h * 0.5));
    if r <= 0.5 {
        return Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect);
    }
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

#[allow(clippy::too_many_arguments)]
fn draw_themed_panel_fill(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    theme: &ThemeStyle,
    _anim_phase: f32,
    slot_idx: usize,
) {
    if theme.frame_style == FrameStyle::LiquidChrome {
        // Brushed dark liquid-titanium metallic vertical gradient
        if let Some(path) = rounded_rect_path(x, y, w, h, theme.corner_radius) {
            let p0 = theme.panel_bg;
            let top = Color::from_rgba8(
                p0[0].saturating_add(24),
                p0[1].saturating_add(28),
                p0[2].saturating_add(34),
                p0[3],
            );
            let mid = Color::from_rgba8(
                p0[0].saturating_sub(4),
                p0[1].saturating_sub(4),
                p0[2].saturating_sub(2),
                p0[3],
            );
            let bot = Color::from_rgba8(
                p0[0].saturating_add(10),
                p0[1].saturating_add(13),
                p0[2].saturating_add(18),
                p0[3],
            );
            if let Some(grad) = LinearGradient::new(
                Point::from_xy(x, y),
                Point::from_xy(x, y + h),
                vec![
                    GradientStop::new(0.0, top),
                    GradientStop::new(0.42, mid),
                    GradientStop::new(1.0, bot),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let mut paint = Paint {
                    shader: grad,
                    anti_alias: true,
                    ..Default::default()
                };
                pixmap.fill_path(&path, &paint, FillRule::Winding, render_transform(), None);

                // Crisp static studio diagonal chrome specular sheen ribbon
                let sweep = 0.44 + ((slot_idx as f32 * 0.19) % 0.36);
                let sx = x + sweep * w;
                let sheen_w = (w * 0.36).max(88.0);
                if let Some(sheen) = LinearGradient::new(
                    Point::from_xy(sx - sheen_w, y),
                    Point::from_xy(sx + sheen_w, y + h * 0.72),
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(215, 232, 250, 0)),
                        GradientStop::new(0.46, Color::from_rgba8(225, 238, 255, 26)),
                        GradientStop::new(0.50, Color::from_rgba8(255, 255, 255, 44)),
                        GradientStop::new(0.54, Color::from_rgba8(225, 238, 255, 24)),
                        GradientStop::new(1.0, Color::from_rgba8(215, 232, 250, 0)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    paint.shader = sheen;
                    pixmap.fill_path(&path, &paint, FillRule::Winding, render_transform(), None);
                }
            }
        }
        return;
    }

    if theme.frame_style == FrameStyle::RyzoneHex {
        // Authentic RYZONE .glass-panel matte obsidian frosted glass (#1A1A1A)
        if let Some(path) = rounded_rect_path(x, y, w, h, theme.corner_radius) {
            let p0 = theme.panel_bg;
            let top = Color::from_rgba8(
                p0[0].saturating_add(7),
                p0[1].saturating_add(8),
                p0[2].saturating_add(7),
                p0[3],
            );
            let bot = Color::from_rgba8(
                p0[0].saturating_sub(5),
                p0[1].saturating_sub(4),
                p0[2].saturating_sub(5),
                p0[3].saturating_add(10),
            );
            if let Some(grad) = LinearGradient::new(
                Point::from_xy(x, y),
                Point::from_xy(x, y + h),
                vec![GradientStop::new(0.0, top), GradientStop::new(1.0, bot)],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let paint = Paint {
                    shader: grad,
                    anti_alias: true,
                    ..Default::default()
                };
                pixmap.fill_path(&path, &paint, FillRule::Winding, render_transform(), None);
            }
        }
        return;
    }

    let col = rgba(theme.panel_bg);
    if theme.corner_radius > 0.5 {
        if let Some(path) = rounded_rect_path(x, y, w, h, theme.corner_radius) {
            let mut paint = Paint::default();
            paint.set_color(col);
            paint.anti_alias = true;
            pixmap.fill_path(&path, &paint, FillRule::Winding, render_transform(), None);
        }
    } else {
        fill_rect(pixmap, x, y, w, h, col);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_themed_frame(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    theme: &ThemeStyle,
    is_widget: bool,
    anim_phase: f32,
    slot_idx: usize,
) {
    match theme.frame_style {
        FrameStyle::ReticleHairline => {
            let line = rgb_solid(theme.grid_line);
            draw_hline(pixmap, x, y, w, line);
            draw_hline(pixmap, x, y + h - 1.0, w, line);
            draw_vline(pixmap, x, y, h, line);
            draw_vline(pixmap, x + w - 1.0, y, h, line);

            let tick = rgb_solid(theme.tick_mark);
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
        FrameStyle::SoftCard => {
            if let Some(path) = rounded_rect_path(x + 0.5, y + 0.5, (w - 1.0).max(1.0), (h - 1.0).max(1.0), theme.corner_radius) {
                let mut paint = Paint::default();
                paint.set_color(rgb_solid(theme.grid_line));
                paint.anti_alias = true;
                let stroke = Stroke { width: 1.25, ..Default::default() };
                pixmap.stroke_path(&path, &paint, &stroke, render_transform(), None);
            }
        }
        FrameStyle::DoubleBezel => {
            let outer = rgb_solid(theme.grid_line);
            draw_hline(pixmap, x, y, w, outer);
            draw_hline(pixmap, x, y + h - 1.0, w, outer);
            draw_vline(pixmap, x, y, h, outer);
            draw_vline(pixmap, x + w - 1.0, y, h, outer);

            if is_widget && w > 24.0 && h > 24.0 {
                let inner = Color::from_rgba8(theme.tick_mark[0], theme.tick_mark[1], theme.tick_mark[2], 110);
                draw_hline(pixmap, x + 3.0, y + 3.0, w - 6.0, inner);
                draw_hline(pixmap, x + 3.0, y + h - 4.0, w - 6.0, inner);
                draw_vline(pixmap, x + 3.0, y + 3.0, h - 6.0, inner);
                draw_vline(pixmap, x + w - 4.0, y + 3.0, h - 6.0, inner);
            }
        }
        FrameStyle::BrutalistRule => {
            let line = rgb_solid(theme.grid_line);
            draw_hline(pixmap, x, y, w, line);
            draw_hline(pixmap, x, y + h - 1.0, w, line);
            draw_vline(pixmap, x, y, h, line);
            draw_vline(pixmap, x + w - 1.0, y, h, line);
            if is_widget {
                fill_rect(pixmap, x, y, w, 3.0, rgb_solid(theme.tick_mark));
            }
        }
        FrameStyle::RyzoneHex => {
            // Authentic RYZONE .glass-panel: neutral frosted hairline border + top specular inset + restrained #00FE00 rim-light
            if let Some(path) = rounded_rect_path(x + 0.5, y + 0.5, (w - 1.0).max(1.0), (h - 1.0).max(1.0), theme.corner_radius) {
                let mut paint = Paint::default();
                paint.set_color(Color::from_rgba8(255, 255, 255, 28));
                paint.anti_alias = true;
                let stroke = Stroke { width: 1.15, ..Default::default() };
                pixmap.stroke_path(&path, &paint, &stroke, render_transform(), None);
            }
            if is_widget && w > 64.0 {
                let pad_r = theme.corner_radius.min(w * 0.25);
                // Subtle glass inner top highlight (inset 0 1px 0 rgba(255,255,255,0.08))
                fill_rect(
                    pixmap,
                    x + pad_r,
                    y + 1.5,
                    (w - pad_r * 2.0).max(4.0),
                    1.0,
                    Color::from_rgba8(255, 255, 255, 22),
                );
                // Restrained cinematic RYZONE Green edge-highlight (Brand Style Guide §5 Rim-Lighting)
                let rim_w = ((w - pad_r * 2.0) * 0.34).clamp(44.0, 150.0);
                if let Some(grad) = LinearGradient::new(
                    Point::from_xy(x + pad_r, y),
                    Point::from_xy(x + pad_r + rim_w, y),
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(0, 254, 0, 195)),
                        GradientStop::new(0.55, Color::from_rgba8(0, 254, 0, 72)),
                        GradientStop::new(1.0, Color::from_rgba8(0, 254, 0, 0)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    if let Some(r) = Rect::from_xywh(x + pad_r, y + 0.5, rim_w, 2.0) {
                        let paint = Paint {
                            shader: grad,
                            anti_alias: false,
                            ..Default::default()
                        };
                        pixmap.fill_rect(r, &paint, render_transform(), None);
                    }
                }
            }
            let _ = (anim_phase, slot_idx);
        }
        FrameStyle::LiquidChrome => {
            // Specular metallic gradient rim (bright platinum top-left -> dark gunmetal bottom-right)
            if let Some(path) = rounded_rect_path(x + 0.75, y + 0.75, (w - 1.5).max(1.0), (h - 1.5).max(1.0), theme.corner_radius) {
                let shader = LinearGradient::new(
                    Point::from_xy(x, y),
                    Point::from_xy(x + w * 0.35, y + h),
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(236, 244, 255, 220)),
                        GradientStop::new(0.28, Color::from_rgba8(142, 158, 180, 170)),
                        GradientStop::new(0.75, Color::from_rgba8(54, 64, 80, 180)),
                        GradientStop::new(1.0, Color::from_rgba8(168, 184, 204, 195)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                )
                .unwrap_or_else(|| Shader::SolidColor(rgb_solid(theme.grid_line)));
                let paint = Paint {
                    shader,
                    anti_alias: true,
                    ..Default::default()
                };
                let stroke = Stroke { width: 1.5, ..Default::default() };
                pixmap.stroke_path(&path, &paint, &stroke, render_transform(), None);
            }
            // Crisp specular top inner rim highlight
            if is_widget && w > 40.0 {
                let pad_r = theme.corner_radius.min(w * 0.25);
                fill_rect(
                    pixmap,
                    x + pad_r,
                    y + 2.0,
                    (w - pad_r * 2.0).max(4.0),
                    1.0,
                    Color::from_rgba8(255, 255, 255, 95),
                );
            }
        }
        FrameStyle::MinimalFlat => {
            // Ultra-minimalist whisper-thin 1px separation only — zero ticks, zero visual clutter
            let line = rgb_solid(theme.grid_line);
            draw_hline(pixmap, x, y + h - 1.0, w, line);
            draw_vline(pixmap, x + w - 1.0, y, h, line);
        }
    }
}

fn draw_themed_indicator(pixmap: &mut Pixmap, x: f32, y: f32, color: [u8; 3], theme: &ThemeStyle) {
    let col = rgb_solid(color);
    match theme.indicator_style {
        IndicatorStyle::SquareLed => fill_rect(pixmap, x, y, 8.0, 8.0, col),
        IndicatorStyle::RoundDot => {
            if theme.frame_style == FrameStyle::RyzoneHex {
                // Soft .zone-eyebrow-dot luminous halo from ryzone.de
                if let Some(halo) = PathBuilder::from_circle(x + 4.0, y + 4.0, 8.5) {
                    let mut hp = Paint::default();
                    hp.set_color(Color::from_rgba8(color[0], color[1], color[2], 54));
                    hp.anti_alias = true;
                    pixmap.fill_path(&halo, &hp, FillRule::Winding, render_transform(), None);
                }
            }
            if let Some(path) = PathBuilder::from_circle(x + 4.0, y + 4.0, 4.0) {
                let mut paint = Paint::default();
                paint.set_color(col);
                paint.anti_alias = true;
                pixmap.fill_path(&path, &paint, FillRule::Winding, render_transform(), None);
            }
        }
        IndicatorStyle::PillBar => {
            if let Some(path) = rounded_rect_path(x + 1.0, y - 1.5, 4.0, 12.0, 2.0) {
                let mut paint = Paint::default();
                paint.set_color(col);
                paint.anti_alias = true;
                pixmap.fill_path(&path, &paint, FillRule::Winding, render_transform(), None);
            }
        }
    }
}

/// Official RYZONE static Tech-Noir LiquidBackdrop + Blueprint Grid (from ryzone.de CSS).
fn draw_ryzone_cd_backdrop(pixmap: &mut Pixmap, w: f32, h: f32) {
    // 1. Deep matte charcoal vertical gradient (#0c0d0c -> #141514 -> #090a09)
    if let (Some(r), Some(grad)) = (
        Rect::from_xywh(0.0, 0.0, w, h),
        LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(0.0, h),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(12, 13, 12, 255)),
                GradientStop::new(0.50, Color::from_rgba8(20, 21, 20, 255)),
                GradientStop::new(1.0, Color::from_rgba8(9, 10, 9, 255)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ),
    ) {
        let paint = Paint { shader: grad, ..Default::default() };
        pixmap.fill_rect(r, &paint, render_transform(), None);
    }

    // 2. Subtle upper-right RYZONE Green light source + soft lower-left white ambient
    if let (Some(r), Some(rg)) = (
        Rect::from_xywh(0.0, 0.0, w, h),
        RadialGradient::new(
            Point::from_xy(w * 0.68, h * 0.24),
            Point::from_xy(w * 0.68, h * 0.24),
            w.max(h) * 0.55,
            vec![
                GradientStop::new(0.0, Color::from_rgba8(0, 254, 0, 22)),
                GradientStop::new(0.40, Color::from_rgba8(0, 254, 0, 8)),
                GradientStop::new(1.0, Color::from_rgba8(0, 254, 0, 0)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ),
    ) {
        let paint = Paint { shader: rg, ..Default::default() };
        pixmap.fill_rect(r, &paint, render_transform(), None);
    }

    // 3. Delicate Blueprint Technical Grid (24px subtle white + 120px faint RYZONE Green)
    let fine = Color::from_rgba8(255, 255, 255, 8);
    let major = Color::from_rgba8(0, 254, 0, 12);
    let mut gx = 24.0;
    while gx < w {
        let is_major = ((gx as i32) % 120) == 0;
        draw_vline(pixmap, gx, 0.0, h, if is_major { major } else { fine });
        gx += 24.0;
    }
    let mut gy = 24.0;
    while gy < h {
        let is_major = ((gy as i32) % 120) == 0;
        draw_hline(pixmap, 0.0, gy, w, if is_major { major } else { fine });
        gy += 24.0;
    }

    // 4. Cinematic outer edge vignette (.backdrop-vignette)
    if let (Some(r), Some(vig)) = (
        Rect::from_xywh(0.0, 0.0, w, h),
        RadialGradient::new(
            Point::from_xy(w * 0.5, h * 0.48),
            Point::from_xy(w * 0.5, h * 0.48),
            w.max(h) * 0.68,
            vec![
                GradientStop::new(0.0, Color::from_rgba8(0, 0, 0, 0)),
                GradientStop::new(0.55, Color::from_rgba8(2, 3, 2, 48)),
                GradientStop::new(1.0, Color::from_rgba8(0, 0, 0, 165)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ),
    ) {
        let paint = Paint { shader: vig, ..Default::default() };
        pixmap.fill_rect(r, &paint, render_transform(), None);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_themed_bar(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    segments: usize,
    frac: f32,
    color: [u8; 3],
    theme: &ThemeStyle,
) {
    let f = frac.clamp(0.0, 1.0);
    let on_col = rgb_solid(color);
    let off_col = rgb_solid(theme.seg_off);

    match theme.bar_style {
        BarStyle::Segmented => {
            let segs = segments.max(4);
            let gap = 3.0;
            let seg_w = ((w - gap * (segs.saturating_sub(1) as f32)) / segs as f32).max(2.0);
            let lit = (f * segs as f32).round() as usize;
            for i in 0..segs {
                let sx = x + (i as f32) * (seg_w + gap);
                fill_rect(pixmap, sx, y, seg_w, h, if i < lit { on_col } else { off_col });
            }
        }
        BarStyle::SmoothSolid => {
            let rad = (h * 0.5).min(6.0);
            if let Some(track) = rounded_rect_path(x, y, w, h, rad) {
                let mut paint = Paint::default();
                paint.set_color(off_col);
                paint.anti_alias = true;
                pixmap.fill_path(&track, &paint, FillRule::Winding, render_transform(), None);
            }
            let fw = (w * f).max(if f > 0.01 { h } else { 0.0 }).min(w);
            if fw > 1.0 {
                if let Some(fill) = rounded_rect_path(x, y, fw, h, rad) {
                    let mut paint = Paint::default();
                    paint.set_color(on_col);
                    paint.anti_alias = true;
                    pixmap.fill_path(&fill, &paint, FillRule::Winding, render_transform(), None);
                }
            }
        }
        BarStyle::ThinRail => {
            let rail_h = 4.0;
            let ry = y + (h - rail_h) * 0.5;
            fill_rect(pixmap, x, ry, w, rail_h, off_col);
            let fw = (w * f).clamp(0.0, w);
            if fw > 0.5 {
                fill_rect(pixmap, x, ry, fw, rail_h, on_col);
                fill_rect(pixmap, (x + fw - 2.0).max(x), y + 1.0, 2.5, (h - 2.0).max(4.0), on_col);
            }
        }
    }
}

fn draw_themed_cpu_trace(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    history: &[f32],
    theme: &ThemeStyle,
) {
    let (bg_alpha, border_alpha) = match theme.frame_style {
        FrameStyle::LiquidChrome => (110, 115),
        FrameStyle::RyzoneHex => (135, 165),
        _ => (255, 255),
    };
    fill_rect(
        pixmap,
        x,
        y,
        w,
        h,
        Color::from_rgba8(theme.trace_bg[0], theme.trace_bg[1], theme.trace_bg[2], bg_alpha),
    );
    let edge = Color::from_rgba8(theme.grid_line[0], theme.grid_line[1], theme.grid_line[2], border_alpha);
    draw_hline(pixmap, x, y, w, edge);
    draw_hline(pixmap, x, y + h - 1.0, w, edge);
    draw_hline(
        pixmap,
        x,
        y + h * 0.5,
        w,
        Color::from_rgba8(theme.grid_line[0], theme.grid_line[1], theme.grid_line[2], 110),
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
        paint.set_color(Color::from_rgba8(theme.accent[0], theme.accent[1], theme.accent[2], 38));
        paint.anti_alias = true;
        pixmap.fill_path(&fill_path, &paint, FillRule::Winding, render_transform(), None);
    }

    if let Some(line_path) = pb_line.finish() {
        let mut paint = Paint::default();
        paint.set_color(rgb_solid(theme.accent));
        paint.anti_alias = true;
        let stroke = Stroke { width: 2.0, ..Default::default() };
        pixmap.stroke_path(&line_path, &paint, &stroke, render_transform(), None);
    }
}

fn draw_carousel_ticks_themed(
    pixmap: &mut Pixmap,
    w: f32,
    h: f32,
    active: usize,
    total: usize,
    theme: &ThemeStyle,
) {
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
            rgb_solid(theme.accent)
        } else {
            rgb_solid(theme.tick_mark)
        };
        fill_rect(pixmap, x, y - th * 0.5, tw, th, col);
        x += tw + gap;
    }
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
    pixmap.fill_rect(rect, &paint, render_transform(), None);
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
            pixmap.fill_path(&path, &paint, FillRule::Winding, render_transform(), None);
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
    let off_col = Color::from_rgba8(23, 27, 34, 255);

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
        pixmap.fill_path(&fill_path, &paint, FillRule::Winding, render_transform(), None);
    }

    if let Some(line_path) = pb_line.finish() {
        let mut paint = Paint::default();
        paint.set_color(rgb_solid(SIGNAL_MINT));
        paint.anti_alias = true;
        let stroke = Stroke {
            width: 2.0,
            ..Default::default()
        };
        pixmap.stroke_path(&line_path, &paint, &stroke, render_transform(), None);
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
