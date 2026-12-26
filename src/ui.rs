use crate::autostart;
use crate::config::{AppConfig, DashboardView, Orientation};
use crate::device::ConnectionStatus;
use crate::i18n::{self, Language};
use crate::plugins::bambulab::BambuState;
use crate::plugins::weather::WeatherState;
use crate::plugins::wow::{format_gold, WowState};
use eframe::egui;
use image::RgbaImage;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const EMBEDDED_SANS: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk.ttf");
const EMBEDDED_MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono.ttf");

// Tech Noir obsidian-carbon hardware utility palette
const BG_CANVAS: egui::Color32 = egui::Color32::from_rgb(9, 10, 12);
const BG_CHROME: egui::Color32 = egui::Color32::from_rgb(13, 15, 18);
const BG_SURFACE: egui::Color32 = egui::Color32::from_rgb(18, 20, 24);
const BG_ELEVATED: egui::Color32 = egui::Color32::from_rgb(25, 29, 35);
const BG_INPUT: egui::Color32 = egui::Color32::from_rgb(10, 12, 14);

const BORDER_HAIRLINE: egui::Color32 = egui::Color32::from_rgb(32, 36, 43);
const BORDER_ACTIVE: egui::Color32 = egui::Color32::from_rgb(52, 60, 72);

const TEXT_PRIMARY: egui::Color32 = egui::Color32::from_rgb(242, 244, 247);
const TEXT_SECONDARY: egui::Color32 = egui::Color32::from_rgb(148, 158, 172);
const TEXT_MUTED: egui::Color32 = egui::Color32::from_rgb(102, 112, 126);

const ACCENT: egui::Color32 = egui::Color32::from_rgb(46, 230, 166);
const ACCENT_TINT: egui::Color32 = egui::Color32::from_rgb(16, 40, 34);
const ACCENT_EDGE: egui::Color32 = egui::Color32::from_rgb(38, 138, 104);
const STATUS_AMBER: egui::Color32 = egui::Color32::from_rgb(242, 169, 59);
const STATUS_RED: egui::Color32 = egui::Color32::from_rgb(240, 72, 72);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Display,
    Widgets,
    Settings,
}

#[derive(Clone, Copy)]
enum NavIcon {
    Display,
    Widgets,
    Settings,
    TrayHide,
    Power,
}

pub fn configure_theme(ctx: &egui::Context) {
    // Load bundled Space Grotesk + JetBrains Mono for consistent cross-platform typography
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "space_grotesk".to_owned(),
        egui::FontData::from_static(EMBEDDED_SANS),
    );
    fonts.font_data.insert(
        "jetbrains_mono".to_owned(),
        egui::FontData::from_static(EMBEDDED_MONO),
    );
    if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        fam.insert(0, "space_grotesk".to_owned());
    }
    if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        fam.insert(0, "jetbrains_mono".to_owned());
    }
    ctx.set_fonts(fonts);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_CANVAS;
    visuals.window_fill = BG_CANVAS;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = BG_SURFACE;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.window_stroke = egui::Stroke::new(1.0_f32, BORDER_HAIRLINE);
    visuals.window_rounding = egui::Rounding::same(4.0);

    visuals.selection.bg_fill = ACCENT_TINT;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, ACCENT_EDGE);

    let r = egui::Rounding::same(3.0);
    visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER_HAIRLINE);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.rounding = r;

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_SURFACE;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER_HAIRLINE);
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.rounding = r;

    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(33, 38, 46);
    visuals.widgets.hovered.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, BORDER_ACTIVE);
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.rounding = r;

    visuals.widgets.active.bg_fill = ACCENT_TINT;
    visuals.widgets.active.weak_bg_fill = ACCENT_TINT;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.active.rounding = r;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(11.0, 6.0);
    style.spacing.slider_width = 176.0;
    style.spacing.interact_size = egui::vec2(38.0, 26.0);
    ctx.set_style(style);
}

pub struct MiraApp {
    active_tab: NavTab,
    config: AppConfig,
    config_tx: watch::Sender<AppConfig>,
    preview: Arc<Mutex<Option<RgbaImage>>>,
    preview_tex: Option<egui::TextureHandle>,
    status: Arc<Mutex<ConnectionStatus>>,
    weather: watch::Receiver<WeatherState>,
    bambu: watch::Receiver<BambuState>,
    wow: watch::Receiver<WowState>,
    active_view_live: Arc<Mutex<DashboardView>>,
    carousel_skip: Arc<AtomicU64>,
    allow_exit: Arc<AtomicBool>,
    tray: Option<crate::tray::TrayHandle>,
    dirty_since: Option<Instant>,
    last_save_ok: Option<Result<(), String>>,
    autostart_notice: Option<(String, bool)>,
    was_minimized: bool,
}

impl MiraApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        config: AppConfig,
        config_tx: watch::Sender<AppConfig>,
        preview: Arc<Mutex<Option<RgbaImage>>>,
        status: Arc<Mutex<ConnectionStatus>>,
        weather: watch::Receiver<WeatherState>,
        bambu: watch::Receiver<BambuState>,
        wow: watch::Receiver<WowState>,
        active_view_live: Arc<Mutex<DashboardView>>,
        carousel_skip: Arc<AtomicU64>,
        allow_exit: Arc<AtomicBool>,
        tray: Option<crate::tray::TrayHandle>,
    ) -> Self {
        Self {
            active_tab: NavTab::Display,
            config,
            config_tx,
            preview,
            preview_tex: None,
            status,
            weather,
            bambu,
            wow,
            active_view_live,
            carousel_skip,
            allow_exit,
            tray,
            dirty_since: None,
            last_save_ok: None,
            autostart_notice: None,
            was_minimized: false,
        }
    }

    fn lang(&self) -> Language {
        self.config.general.language
    }

    fn push_config(&mut self, immediate_save: bool) {
        self.config.sanitize();
        let _ = self.config_tx.send(self.config.clone());
        if immediate_save {
            self.save_now();
        } else {
            self.dirty_since = Some(Instant::now());
        }
    }

    fn save_now(&mut self) {
        self.dirty_since = None;
        match self.config.save() {
            Ok(()) => self.last_save_ok = Some(Ok(())),
            Err(e) => self.last_save_ok = Some(Err(e.to_string())),
        }
    }

    fn apply_autostart(&mut self) {
        let lang = self.lang();
        match autostart::sync_autostart(
            self.config.general.autostart,
            self.config.general.start_minimized,
        ) {
            Ok(()) => {
                let key = if self.config.general.autostart {
                    if self.config.general.start_minimized {
                        "settings.autostart_on_minimized"
                    } else {
                        "settings.autostart_on"
                    }
                } else {
                    "settings.autostart_off"
                };
                self.autostart_notice = Some((i18n::t(lang, key), true));
            }
            Err(e) => {
                let err = e.to_string();
                self.autostart_notice = Some((
                    i18n::t_args(lang, "settings.autostart_error", &[("error", &err)]),
                    false,
                ));
            }
        }
    }
}

impl eframe::App for MiraApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested())
            && self.config.general.close_to_tray
            && !self.allow_exit.load(Ordering::SeqCst)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        let minimized_now = ctx.input(|i| i.viewport().minimized == Some(true));
        if minimized_now && !self.was_minimized && self.config.general.minimize_to_tray {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        self.was_minimized = minimized_now;

        if let Some(since) = self.dirty_since {
            if since.elapsed() >= Duration::from_millis(600) {
                self.save_now();
            }
        }

        ctx.request_repaint_after(Duration::from_millis(350));

        if let Ok(guard) = self.preview.lock() {
            if let Some(img) = guard.as_ref() {
                let size = [img.width() as usize, img.height() as usize];
                let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                match &mut self.preview_tex {
                    Some(tex) => tex.set(color_img, egui::TextureOptions::LINEAR),
                    None => {
                        self.preview_tex = Some(ctx.load_texture(
                            "d69_preview",
                            color_img,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
            }
        }

        let lang = self.lang();
        let dev_status = self.status.lock().map(|s| s.clone()).unwrap_or_default();
        let weather_state = self.weather.borrow().clone();
        let bambu_state = self.bambu.borrow().clone();
        let wow_state = self.wow.borrow().clone();
        let live_view = self
            .active_view_live
            .lock()
            .map(|v| *v)
            .unwrap_or(self.config.dashboard.active_view);

        // 1. Machined Top Chrome Bar
        egui::TopBottomPanel::top("top_bar")
            .exact_height(46.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_CHROME)
                    .inner_margin(egui::Margin::symmetric(18.0, 8.0))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_HAIRLINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Geometric MiraLite display mark (authored vector)
                    let (mark_rect, _) =
                        ui.allocate_exact_size(egui::vec2(20.0, 12.0), egui::Sense::hover());
                    let p = ui.painter();
                    p.rect_stroke(
                        mark_rect,
                        egui::Rounding::same(1.5),
                        egui::Stroke::new(1.4_f32, TEXT_PRIMARY),
                    );
                    p.rect_filled(
                        egui::Rect::from_min_size(
                            mark_rect.right_top() + egui::vec2(-5.5, 3.0),
                            egui::vec2(3.0, 3.0),
                        ),
                        0.0,
                        ACCENT,
                    );

                    ui.label(
                        egui::RichText::new("MiraLite")
                            .size(15.5)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "app.subtitle"))
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );

                    ui.add_space(14.0);
                    let (led_col, status_txt) = if dev_status.connected {
                        let frames = dev_status.frames_sent.to_string();
                        (
                            ACCENT,
                            i18n::t_args(lang, "app.status.connected", &[("frames", &frames)]),
                        )
                    } else {
                        (STATUS_AMBER, i18n::t(lang, "app.status.preview_mode"))
                    };
                    status_badge(ui, led_col, &status_txt);

                    if self.config.general.demo_mode {
                        ui.add_space(6.0);
                        let demo_btn = egui::Button::new(
                            egui::RichText::new(i18n::t(lang, "app.status.demo_badge"))
                                .size(10.5)
                                .monospace()
                                .color(STATUS_AMBER),
                        )
                        .fill(egui::Color32::from_rgb(36, 26, 12))
                        .stroke(egui::Stroke::new(1.0_f32, STATUS_AMBER))
                        .rounding(egui::Rounding::same(3.0));
                        if ui
                            .add(demo_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.active_tab = NavTab::Settings;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.dirty_since.is_some() {
                            ui.label(
                                egui::RichText::new(i18n::t(lang, "app.save.saving"))
                                    .size(11.5)
                                    .monospace()
                                    .color(TEXT_MUTED),
                            );
                        } else if let Some(res) = &self.last_save_ok {
                            match res {
                                Ok(()) => {
                                    ui.label(
                                        egui::RichText::new(i18n::t(lang, "app.save.saved"))
                                            .size(11.5)
                                            .monospace()
                                            .color(ACCENT),
                                    );
                                }
                                Err(err) => {
                                    ui.label(
                                        egui::RichText::new(i18n::t_args(
                                            lang,
                                            "app.save.error",
                                            &[("error", err)],
                                        ))
                                        .size(11.5)
                                        .color(STATUS_RED),
                                    );
                                }
                            }
                        }
                    });
                });
            });

        // 2. Precision Left Sidebar (no eyebrow kickers, crisp vector icons)
        egui::SidePanel::left("nav_rail")
            .exact_width(206.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(BG_CHROME)
                    .inner_margin(egui::Margin::symmetric(12.0, 16.0))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_HAIRLINE)),
            )
            .show(ctx, |ui| {
                nav_item(
                    ui,
                    &mut self.active_tab,
                    NavTab::Display,
                    NavIcon::Display,
                    &i18n::t(lang, "nav.display"),
                );
                nav_item(
                    ui,
                    &mut self.active_tab,
                    NavTab::Widgets,
                    NavIcon::Widgets,
                    &i18n::t(lang, "nav.widgets"),
                );
                nav_item(
                    ui,
                    &mut self.active_tab,
                    NavTab::Settings,
                    NavIcon::Settings,
                    &i18n::t(lang, "nav.settings"),
                );

                ui.add_space(18.0);
                hairline_divider(ui);
                ui.add_space(12.0);

                sidebar_plugin_row(
                    ui,
                    lang,
                    &i18n::t(lang, "nav.plugin_bambu"),
                    self.config.bambulab.enabled,
                    bambu_state.connected,
                    &mut self.active_tab,
                );
                sidebar_plugin_row(
                    ui,
                    lang,
                    &i18n::t(lang, "nav.plugin_wow"),
                    self.config.wow.enabled,
                    wow_state.source != crate::plugins::wow::WowDataSource::None,
                    &mut self.active_tab,
                );

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(2.0);
                    if sidebar_action_button(
                        ui,
                        NavIcon::Power,
                        &i18n::t(lang, "nav.quit"),
                        false,
                    ) {
                        self.allow_exit.store(true, Ordering::SeqCst);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if sidebar_action_button(
                        ui,
                        NavIcon::TrayHide,
                        &i18n::t(lang, "nav.hide_to_tray"),
                        true,
                    ) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    }
                });
            });

        // 3. Main Content Canvas
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_CANVAS)
                    .inner_margin(egui::Margin::symmetric(26.0, 22.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.active_tab {
                        NavTab::Display => self.render_display_tab(ui, live_view),
                        NavTab::Widgets => self.render_widgets_tab(ui, &weather_state),
                        NavTab::Settings => {
                            self.render_settings_tab(ui, &bambu_state, &wow_state)
                        }
                    });
            });
    }
}

impl MiraApp {
    fn render_display_tab(&mut self, ui: &mut egui::Ui, live_view: DashboardView) {
        let lang = self.lang();
        page_header(
            ui,
            &i18n::t(lang, "display.title"),
            &i18n::t(lang, "display.subtitle"),
        );
        ui.add_space(14.0);

        // Machined D69 Hardware Preview Bezel (single clean surface, no nested card)
        egui::Frame::none()
            .fill(egui::Color32::from_rgb(7, 8, 10))
            .inner_margin(egui::Margin::same(14.0))
            .rounding(egui::Rounding::same(4.0))
            .stroke(egui::Stroke::new(1.0_f32, BORDER_ACTIVE))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (led, _) = ui.allocate_exact_size(egui::vec2(6.0, 6.0), egui::Sense::hover());
                    ui.painter().rect_filled(led, 0.0, ACCENT);
                    let view_up = live_view.label(lang).to_uppercase();
                    ui.label(
                        egui::RichText::new(i18n::t_args(
                            lang,
                            "display.live_badge",
                            &[("view", &view_up)],
                        ))
                        .size(11.5)
                        .monospace()
                        .color(ACCENT),
                    );
                    let (cw, ch) = self.config.device.orientation.canvas_size();
                    ui.label(
                        egui::RichText::new(format!(
                            "{cw}×{ch}  {} FPS",
                            self.config.device.fps
                        ))
                        .size(11.5)
                        .monospace()
                        .color(TEXT_MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.config.dashboard.carousel_enabled
                            && ui.button(i18n::t(lang, "display.next_dashboard")).clicked()
                        {
                            self.carousel_skip.fetch_add(1, Ordering::Relaxed);
                        }
                    });
                });
                ui.add_space(10.0);

                if let Some(tex) = &self.preview_tex {
                    let avail_w = ui.available_width().min(860.0);
                    let tex_size = tex.size_vec2();
                    let aspect = (tex_size.y / tex_size.x.max(1.0)).max(0.2);
                    let (draw_w, draw_h) =
                        if self.config.device.orientation == Orientation::Portrait {
                            let h = 340.0_f32;
                            ((h / aspect).min(avail_w), h)
                        } else {
                            (avail_w, avail_w * aspect)
                        };
                    let img_resp = ui.image((tex.id(), egui::vec2(draw_w, draw_h)));
                    ui.painter().rect_stroke(
                        img_resp.rect,
                        0.0,
                        egui::Stroke::new(1.0_f32, BORDER_HAIRLINE),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "display.initializing"))
                            .monospace()
                            .color(TEXT_MUTED),
                    );
                }
            });

        ui.add_space(16.0);

        let mut changed = false;
        let mut immediate = false;

        ui.columns(2, |cols| {
            surface_panel(&mut cols[0], |ui| {
                panel_heading(ui, &i18n::t(lang, "display.carousel_card"));
                ui.add_space(8.0);

                ui.label(
                    egui::RichText::new(i18n::t(lang, "display.active_view"))
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for view in DashboardView::ALL {
                        if !view.is_available(&self.config) {
                            continue;
                        }
                        if ui
                            .selectable_value(
                                &mut self.config.dashboard.active_view,
                                view,
                                view.label(lang),
                            )
                            .changed()
                        {
                            changed = true;
                            immediate = true;
                        }
                    }
                });

                if !self.config.bambulab.enabled || !self.config.wow.enabled {
                    ui.add_space(4.0);
                    if ui
                        .link(
                            egui::RichText::new(i18n::t(lang, "display.enable_plugins_link"))
                                .size(11.5)
                                .color(ACCENT),
                        )
                        .clicked()
                    {
                        self.active_tab = NavTab::Settings;
                    }
                }

                ui.add_space(10.0);
                hairline_divider(ui);
                ui.add_space(10.0);

                if setting_toggle_row(
                    ui,
                    &i18n::t(lang, "display.carousel_toggle"),
                    &i18n::t(lang, "display.carousel_desc"),
                    &mut self.config.dashboard.carousel_enabled,
                ) {
                    changed = true;
                    immediate = true;
                }

                if self.config.dashboard.carousel_enabled {
                    ui.add_space(8.0);
                    if ui
                        .add(
                            egui::Slider::new(
                                &mut self.config.dashboard.carousel_interval_secs,
                                3..=120,
                            )
                            .text(i18n::t(lang, "display.seconds")),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "display.carousel_views"))
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for view in DashboardView::ALL {
                            if !view.is_available(&self.config) {
                                continue;
                            }
                            let mut included = self.config.dashboard.carousel_views.contains(&view);
                            if ui.checkbox(&mut included, view.label(lang)).changed() {
                                if included {
                                    if !self.config.dashboard.carousel_views.contains(&view) {
                                        self.config.dashboard.carousel_views.push(view);
                                    }
                                } else if self.config.dashboard.carousel_views.len() > 1 {
                                    self.config.dashboard.carousel_views.retain(|v| *v != view);
                                }
                                changed = true;
                                immediate = true;
                            }
                        }
                    });
                }
            });

            surface_panel(&mut cols[1], |ui| {
                panel_heading(ui, &i18n::t(lang, "display.panel_card"));
                ui.add_space(8.0);

                if setting_toggle_row(
                    ui,
                    &i18n::t(lang, "display.wake_toggle"),
                    &i18n::t(lang, "display.wake_desc"),
                    &mut self.config.device.screen_on,
                ) {
                    changed = true;
                    immediate = true;
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "display.orientation"))
                            .size(12.5)
                            .color(TEXT_SECONDARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .selectable_value(
                                &mut self.config.device.orientation,
                                Orientation::Portrait,
                                i18n::t(lang, "display.portrait"),
                            )
                            .changed()
                        {
                            changed = true;
                            immediate = true;
                        }
                        if ui
                            .selectable_value(
                                &mut self.config.device.orientation,
                                Orientation::Landscape,
                                i18n::t(lang, "display.landscape"),
                            )
                            .changed()
                        {
                            changed = true;
                            immediate = true;
                        }
                    });
                });

                ui.add_space(6.0);
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.config.device.brightness, 0..=100)
                            .text(i18n::t(lang, "display.brightness")),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.config.device.fps, 1..=10)
                            .text(i18n::t(lang, "display.fps")),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.config.device.jpeg_quality, 30..=95)
                            .text(i18n::t(lang, "display.jpeg_quality")),
                    )
                    .changed();

                ui.add_space(10.0);
                hairline_divider(ui);
                ui.add_space(10.0);

                ui.label(
                    egui::RichText::new(i18n::t(lang, "display.background_title"))
                        .size(12.5)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button(i18n::t(lang, "display.choose_file")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Images / GIF", &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
                            .pick_file()
                        {
                            self.config.background.image_path = Some(path);
                            changed = true;
                            immediate = true;
                        }
                    }
                    if self.config.background.image_path.is_some()
                        && ui.button(i18n::t(lang, "display.remove")).clicked()
                    {
                        self.config.background.image_path = None;
                        changed = true;
                        immediate = true;
                    }
                });
                if let Some(p) = &self.config.background.image_path {
                    ui.label(
                        egui::RichText::new(p.display().to_string())
                            .size(11.0)
                            .monospace()
                            .color(TEXT_MUTED),
                    );
                }
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.config.background.dim_opacity, 0.0..=0.95)
                            .text(i18n::t(lang, "display.dim_opacity")),
                    )
                    .changed();
            });
        });

        if changed {
            self.push_config(immediate);
        }
    }

    fn render_widgets_tab(&mut self, ui: &mut egui::Ui, weather_state: &WeatherState) {
        let lang = self.lang();
        page_header(
            ui,
            &i18n::t(lang, "widgets.title"),
            &i18n::t(lang, "widgets.subtitle"),
        );
        ui.add_space(16.0);

        let mut changed = false;
        let mut immediate = false;

        surface_panel(ui, |ui| {
            if setting_toggle_row(
                ui,
                &i18n::t(lang, "widgets.clock_title"),
                &i18n::t(lang, "widgets.clock_desc"),
                &mut self.config.widgets.clock,
            ) {
                changed = true;
                immediate = true;
            }

            ui.add_space(6.0);
            hairline_divider(ui);
            ui.add_space(6.0);

            if setting_toggle_row(
                ui,
                &i18n::t(lang, "widgets.weather_title"),
                &i18n::t(lang, "widgets.weather_desc"),
                &mut self.config.widgets.weather,
            ) {
                changed = true;
                immediate = true;
            }
            if self.config.widgets.weather {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "widgets.city_label"))
                            .size(12.5)
                            .color(TEXT_SECONDARY),
                    );
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.config.weather.city)
                                .desired_width(220.0)
                                .hint_text(i18n::t(lang, "widgets.city_hint")),
                        )
                        .changed();
                    if let Some(temp) = weather_state.temperature_c {
                        ui.label(
                            egui::RichText::new(format!(
                                "{}: {:.1}°C ({})",
                                weather_state.city,
                                temp,
                                weather_state.condition_label(lang)
                            ))
                            .size(12.0)
                            .monospace()
                            .color(ACCENT),
                        );
                    } else if let Some(err) = &weather_state.last_error {
                        ui.label(
                            egui::RichText::new(i18n::t_args(
                                lang,
                                "widgets.weather_error",
                                &[("error", err)],
                            ))
                            .size(11.5)
                            .color(STATUS_AMBER),
                        );
                    }
                });
            }

            ui.add_space(6.0);
            hairline_divider(ui);
            ui.add_space(6.0);

            if setting_toggle_row(
                ui,
                &i18n::t(lang, "widgets.sysmon_title"),
                &i18n::t(lang, "widgets.sysmon_desc"),
                &mut self.config.widgets.sysmon,
            ) {
                changed = true;
                immediate = true;
            }

            ui.add_space(6.0);
            hairline_divider(ui);
            ui.add_space(6.0);

            if setting_toggle_row(
                ui,
                &i18n::t(lang, "widgets.media_title"),
                &i18n::t(lang, "widgets.media_desc"),
                &mut self.config.widgets.media,
            ) {
                changed = true;
                immediate = true;
            }
        });

        if changed {
            self.push_config(immediate);
        }
    }

    fn render_settings_tab(
        &mut self,
        ui: &mut egui::Ui,
        bambu_state: &BambuState,
        wow_state: &WowState,
    ) {
        let lang = self.lang();
        page_header(
            ui,
            &i18n::t(lang, "settings.title"),
            &i18n::t(lang, "settings.subtitle"),
        );
        ui.add_space(16.0);

        let mut changed = false;
        let mut immediate = false;
        let mut sync_autostart_needed = false;

        // 1. App & Startup
        surface_panel(ui, |ui| {
            panel_heading(ui, &i18n::t(lang, "settings.app_card"));
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "settings.language_title"))
                            .size(13.0)
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "settings.language_desc"))
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for l in Language::ALL.into_iter().rev() {
                        if ui
                            .selectable_value(
                                &mut self.config.general.language,
                                l,
                                l.native_label(),
                            )
                            .changed()
                        {
                            if let Some(t) = &self.tray {
                                t.set_language(self.config.general.language);
                            }
                            changed = true;
                            immediate = true;
                        }
                    }
                });
            });

            ui.add_space(6.0);
            hairline_divider(ui);
            ui.add_space(6.0);

            if setting_toggle_row(
                ui,
                &i18n::t(lang, "settings.autostart_title"),
                &i18n::t(lang, "settings.autostart_desc"),
                &mut self.config.general.autostart,
            ) {
                changed = true;
                immediate = true;
                sync_autostart_needed = true;
            }

            ui.add_enabled_ui(self.config.general.autostart, |ui| {
                if setting_toggle_row(
                    ui,
                    &i18n::t(lang, "settings.start_minimized_title"),
                    &i18n::t(lang, "settings.start_minimized_desc"),
                    &mut self.config.general.start_minimized,
                ) {
                    changed = true;
                    immediate = true;
                    sync_autostart_needed = true;
                }
            });

            if let Some((msg, ok)) = &self.autostart_notice {
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(msg)
                        .size(11.5)
                        .monospace()
                        .color(if *ok { ACCENT } else { STATUS_RED }),
                );
            }

            ui.add_space(6.0);
            hairline_divider(ui);
            ui.add_space(6.0);

            if setting_toggle_row(
                ui,
                &i18n::t(lang, "settings.close_to_tray_title"),
                &i18n::t(lang, "settings.close_to_tray_desc"),
                &mut self.config.general.close_to_tray,
            ) {
                changed = true;
                immediate = true;
            }

            if setting_toggle_row(
                ui,
                &i18n::t(lang, "settings.minimize_to_tray_title"),
                &i18n::t(lang, "settings.minimize_to_tray_desc"),
                &mut self.config.general.minimize_to_tray,
            ) {
                changed = true;
                immediate = true;
            }
        });

        ui.add_space(20.0);

        // 2. Optional Plugins
        panel_heading(ui, &i18n::t(lang, "settings.optional_section"));
        ui.add_space(8.0);

        surface_panel(ui, |ui| {
            let text_w = (ui.available_width() - 56.0).max(160.0);
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2(text_w, 0.0), |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(i18n::t(lang, "settings.bambu_title"))
                                    .size(14.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(6.0);
                            if self.config.bambulab.enabled {
                                let st_lbl = bambu_state.status_label(lang);
                                let (col, txt) = if bambu_state.connected {
                                    (ACCENT, format!("{st_lbl}  {}%", bambu_state.mc_percent))
                                } else {
                                    (STATUS_AMBER, st_lbl)
                                };
                                status_badge(ui, col, &txt);
                            } else {
                                status_badge(ui, TEXT_MUTED, &i18n::t(lang, "plugin_state.disabled"));
                            }
                        });
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(i18n::t(lang, "settings.bambu_desc"))
                                    .size(12.0)
                                    .color(TEXT_SECONDARY),
                            )
                            .wrap(),
                        );
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if toggle_switch(ui, &mut self.config.bambulab.enabled).changed() {
                        changed = true;
                        immediate = true;
                    }
                });
            });

            if self.config.bambulab.enabled {
                ui.add_space(10.0);
                hairline_divider(ui);
                ui.add_space(10.0);

                if setting_toggle_row(
                    ui,
                    &i18n::t(lang, "settings.bambu_overview_title"),
                    &i18n::t(lang, "settings.bambu_overview_desc"),
                    &mut self.config.widgets.bambulab,
                ) {
                    changed = true;
                    immediate = true;
                }
                ui.add_space(8.0);

                egui::Grid::new("bambu_settings_grid")
                    .num_columns(2)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(i18n::t(lang, "settings.bambu_name"))
                                .color(TEXT_SECONDARY),
                        );
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut self.config.bambulab.printer_name)
                                    .desired_width(260.0),
                            )
                            .changed();
                        ui.end_row();

                        ui.label(
                            egui::RichText::new(i18n::t(lang, "settings.bambu_ip"))
                                .color(TEXT_SECONDARY),
                        );
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut self.config.bambulab.ip)
                                    .desired_width(260.0)
                                    .hint_text(i18n::t(lang, "settings.bambu_ip_hint")),
                            )
                            .changed();
                        ui.end_row();

                        ui.label(
                            egui::RichText::new(i18n::t(lang, "settings.bambu_serial"))
                                .color(TEXT_SECONDARY),
                        );
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut self.config.bambulab.serial)
                                    .desired_width(260.0),
                            )
                            .changed();
                        ui.end_row();

                        ui.label(
                            egui::RichText::new(i18n::t(lang, "settings.bambu_access_code"))
                                .color(TEXT_SECONDARY),
                        );
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut self.config.bambulab.access_code)
                                    .password(true)
                                    .desired_width(260.0),
                            )
                            .changed();
                        ui.end_row();
                    });

                let missing_bambu = self.config.bambulab.ip.trim().is_empty()
                    || self.config.bambulab.serial.trim().is_empty()
                    || self.config.bambulab.access_code.trim().is_empty();
                if missing_bambu {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "settings.bambu_missing_fields"))
                            .size(11.5)
                            .color(STATUS_AMBER),
                    );
                } else if let Some(err) = &bambu_state.last_error {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(i18n::t_args(
                            lang,
                            "settings.bambu_conn_note",
                            &[("error", err)],
                        ))
                        .size(11.5)
                        .color(STATUS_AMBER),
                    );
                }
            }
        });

        ui.add_space(10.0);

        surface_panel(ui, |ui| {
            let text_w = (ui.available_width() - 56.0).max(160.0);
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2(text_w, 0.0), |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(i18n::t(lang, "settings.wow_title"))
                                    .size(14.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(6.0);
                            if self.config.wow.enabled {
                                let (col, txt) = match wow_state.source {
                                    crate::plugins::wow::WowDataSource::LivePixel => (
                                        ACCENT,
                                        format!(
                                            "{}  {}",
                                            wow_state.source.badge_label(lang),
                                            format_gold(wow_state.money_copper)
                                        ),
                                    ),
                                    crate::plugins::wow::WowDataSource::SavedVariables => (
                                        TEXT_SECONDARY,
                                        format!(
                                            "{}  {}",
                                            wow_state.source.badge_label(lang),
                                            format_gold(wow_state.money_copper)
                                        ),
                                    ),
                                    crate::plugins::wow::WowDataSource::None => {
                                        (STATUS_AMBER, i18n::t(lang, "settings.wow_wait_badge"))
                                    }
                                };
                                status_badge(ui, col, &txt);
                            } else {
                                status_badge(ui, TEXT_MUTED, &i18n::t(lang, "plugin_state.disabled"));
                            }
                        });
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(i18n::t(lang, "settings.wow_desc"))
                                    .size(12.0)
                                    .color(TEXT_SECONDARY),
                            )
                            .wrap(),
                        );
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if toggle_switch(ui, &mut self.config.wow.enabled).changed() {
                        changed = true;
                        immediate = true;
                    }
                });
            });

            if self.config.wow.enabled {
                ui.add_space(10.0);
                hairline_divider(ui);
                ui.add_space(10.0);

                if setting_toggle_row(
                    ui,
                    &i18n::t(lang, "settings.wow_pixel_title"),
                    &i18n::t(lang, "settings.wow_pixel_desc"),
                    &mut self.config.wow.pixel_bridge_enabled,
                ) {
                    changed = true;
                    immediate = true;
                }

                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(i18n::t(lang, "settings.wow_saved_vars"))
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let input_w = (ui.available_width() - 122.0).max(160.0);
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.config.wow.saved_variables_path)
                                .desired_width(input_w)
                                .hint_text("…\\WTF\\Account\\<NAME>\\SavedVariables\\MiraD69Bridge.lua"),
                        )
                        .changed();
                    if ui.button(i18n::t(lang, "settings.wow_browse")).clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("Lua SavedVariables", &["lua"])
                            .pick_file()
                        {
                            self.config.wow.saved_variables_path = p.display().to_string();
                            changed = true;
                            immediate = true;
                        }
                    }
                });

                ui.add_space(4.0);
                let src = wow_state.source.badge_label(lang);
                let gold = format_gold(wow_state.money_copper);
                let free = wow_state.bag_free.to_string();
                let total = wow_state.bag_total.to_string();
                ui.label(
                    egui::RichText::new(i18n::t_args(
                        lang,
                        "settings.wow_summary",
                        &[
                            ("source", &src),
                            ("gold", &gold),
                            ("free", &free),
                            ("total", &total),
                        ],
                    ))
                    .size(11.5)
                    .monospace()
                    .color(TEXT_MUTED),
                );
            }
        });

        ui.add_space(16.0);

        // 3. Hardware & Config
        surface_panel(ui, |ui| {
            panel_heading(ui, &i18n::t(lang, "settings.hardware_card"));
            ui.add_space(8.0);

            if setting_toggle_row(
                ui,
                &i18n::t(lang, "settings.rotate_title"),
                &i18n::t(lang, "settings.rotate_desc"),
                &mut self.config.device.rotate_landscape_for_hardware,
            ) {
                changed = true;
                immediate = true;
            }

            ui.add_space(6.0);
            hairline_divider(ui);
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "settings.config_file_title"))
                            .size(12.5)
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(AppConfig::config_path().display().to_string())
                            .size(11.0)
                            .monospace()
                            .color(TEXT_MUTED),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(i18n::t(lang, "app.save.now")).clicked() {
                        self.save_now();
                    }
                });
            });
        });

        ui.add_space(16.0);

        // 4. Developer Options
        surface_panel(ui, |ui| {
            panel_heading(ui, &i18n::t(lang, "settings.developer_card"));
            ui.add_space(8.0);

            if setting_toggle_row(
                ui,
                &i18n::t(lang, "settings.demo_title"),
                &i18n::t(lang, "settings.demo_desc"),
                &mut self.config.general.demo_mode,
            ) {
                changed = true;
                immediate = true;
            }
        });

        if sync_autostart_needed {
            self.apply_autostart();
        }
        if changed {
            self.push_config(immediate);
        }
    }
}

fn page_header(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(21.0)
            .strong()
            .color(TEXT_PRIMARY),
    );
    ui.label(
        egui::RichText::new(subtitle)
            .size(12.5)
            .color(TEXT_SECONDARY),
    );
}

fn panel_heading(ui: &mut egui::Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(13.5)
            .strong()
            .color(TEXT_PRIMARY),
    );
}

fn hairline_divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 1.0),
        egui::Sense::hover(),
    );
    ui.painter().rect_filled(rect, 0.0, BORDER_HAIRLINE);
}

fn surface_panel(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::same(16.0))
        .rounding(egui::Rounding::same(4.0))
        .stroke(egui::Stroke::new(1.0_f32, BORDER_HAIRLINE))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
}

fn status_badge(ui: &mut egui::Ui, led_color: egui::Color32, label: &str) {
    egui::Frame::none()
        .fill(BG_SURFACE)
        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
        .rounding(egui::Rounding::same(3.0))
        .stroke(egui::Stroke::new(1.0_f32, BORDER_HAIRLINE))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (rect, _) = ui.allocate_exact_size(egui::vec2(6.0, 6.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 0.0, led_color);
                ui.label(
                    egui::RichText::new(label)
                        .size(11.0)
                        .monospace()
                        .color(TEXT_PRIMARY),
                );
            });
        });
}

fn draw_nav_icon(painter: &egui::Painter, rect: egui::Rect, icon: NavIcon, color: egui::Color32) {
    let s = egui::Stroke::new(1.35_f32, color);
    let c = rect.center();
    match icon {
        NavIcon::Display => {
            let screen = egui::Rect::from_center_size(c + egui::vec2(0.0, -1.5), egui::vec2(13.0, 8.0));
            painter.rect_stroke(screen, 1.0, s);
            painter.line_segment(
                [egui::pos2(c.x - 3.5, screen.bottom() + 2.5), egui::pos2(c.x + 3.5, screen.bottom() + 2.5)],
                s,
            );
        }
        NavIcon::Widgets => {
            for (dx, dy) in [(-3.2, -3.2), (3.2, -3.2), (-3.2, 3.2), (3.2, 3.2)] {
                let r = egui::Rect::from_center_size(c + egui::vec2(dx, dy), egui::vec2(4.4, 4.4));
                painter.rect_stroke(r, 0.5, s);
            }
        }
        NavIcon::Settings => {
            for (dy, knob_x) in [(-4.0, -2.0), (0.0, 2.5), (4.0, -1.0)] {
                painter.line_segment(
                    [egui::pos2(c.x - 6.0, c.y + dy), egui::pos2(c.x + 6.0, c.y + dy)],
                    s,
                );
                painter.rect_filled(
                    egui::Rect::from_center_size(egui::pos2(c.x + knob_x, c.y + dy), egui::vec2(3.2, 3.2)),
                    0.0,
                    color,
                );
            }
        }
        NavIcon::TrayHide => {
            painter.line_segment([egui::pos2(c.x - 5.0, c.y + 4.0), egui::pos2(c.x + 5.0, c.y + 4.0)], s);
            painter.line_segment([egui::pos2(c.x, c.y - 5.0), egui::pos2(c.x, c.y + 1.5)], s);
            painter.line_segment([egui::pos2(c.x - 3.0, c.y - 1.5), egui::pos2(c.x, c.y + 1.5)], s);
            painter.line_segment([egui::pos2(c.x + 3.0, c.y - 1.5), egui::pos2(c.x, c.y + 1.5)], s);
        }
        NavIcon::Power => {
            let r = egui::Rect::from_center_size(c + egui::vec2(0.0, 1.0), egui::vec2(9.0, 9.0));
            painter.rect_stroke(r, 2.0, s);
            painter.line_segment([egui::pos2(c.x, c.y - 5.5), egui::pos2(c.x, c.y)], s);
        }
    }
}

fn nav_item(
    ui: &mut egui::Ui,
    current: &mut NavTab,
    target: NavTab,
    icon: NavIcon,
    label: &str,
) {
    let selected = *current == target;
    let desired = egui::vec2(ui.available_width(), 34.0);
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        *current = target;
    }

    let bg = if selected {
        ACCENT_TINT
    } else if response.hovered() {
        BG_SURFACE
    } else {
        egui::Color32::TRANSPARENT
    };
    let border = if selected {
        ACCENT_EDGE
    } else if response.hovered() {
        BORDER_HAIRLINE
    } else {
        egui::Color32::TRANSPARENT
    };
    let fg = if selected {
        TEXT_PRIMARY
    } else if response.hovered() {
        TEXT_PRIMARY
    } else {
        TEXT_SECONDARY
    };
    let icon_col = if selected { ACCENT } else { fg };

    let p = ui.painter();
    p.rect(
        rect,
        egui::Rounding::same(3.0),
        bg,
        egui::Stroke::new(1.0_f32, border),
    );
    let icon_rect = egui::Rect::from_min_size(rect.min + egui::vec2(10.0, 9.0), egui::vec2(16.0, 16.0));
    draw_nav_icon(p, icon_rect, icon, icon_col);
    p.text(
        egui::pos2(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        fg,
    );
}

fn sidebar_action_button(ui: &mut egui::Ui, icon: NavIcon, label: &str, emphasis: bool) -> bool {
    let desired = egui::vec2(ui.available_width(), 32.0);
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);

    let bg = if response.hovered() {
        BG_ELEVATED
    } else if emphasis {
        BG_SURFACE
    } else {
        egui::Color32::TRANSPARENT
    };
    let border = if response.hovered() {
        BORDER_ACTIVE
    } else {
        BORDER_HAIRLINE
    };
    let fg = if emphasis || response.hovered() {
        TEXT_PRIMARY
    } else {
        TEXT_SECONDARY
    };

    let p = ui.painter();
    p.rect(
        rect,
        egui::Rounding::same(3.0),
        bg,
        egui::Stroke::new(1.0_f32, border),
    );
    let icon_rect = egui::Rect::from_min_size(rect.min + egui::vec2(10.0, 8.0), egui::vec2(16.0, 16.0));
    draw_nav_icon(p, icon_rect, icon, fg);
    p.text(
        egui::pos2(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(12.0),
        fg,
    );
    response.clicked()
}

fn sidebar_plugin_row(
    ui: &mut egui::Ui,
    lang: Language,
    name: &str,
    enabled: bool,
    live: bool,
    active_tab: &mut NavTab,
) {
    let led = if !enabled {
        TEXT_MUTED
    } else if live {
        ACCENT
    } else {
        STATUS_AMBER
    };
    let state_key = if !enabled {
        "plugin_state.off"
    } else if live {
        "plugin_state.active"
    } else {
        "plugin_state.ready"
    };

    let desired = egui::vec2(ui.available_width(), 30.0);
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        *active_tab = NavTab::Settings;
    }

    let p = ui.painter();
    p.rect(
        rect,
        egui::Rounding::same(3.0),
        if response.hovered() { BG_ELEVATED } else { BG_SURFACE },
        egui::Stroke::new(
            1.0_f32,
            if response.hovered() { BORDER_ACTIVE } else { BORDER_HAIRLINE },
        ),
    );
    p.rect_filled(
        egui::Rect::from_center_size(egui::pos2(rect.left() + 13.0, rect.center().y), egui::vec2(6.0, 6.0)),
        0.0,
        led,
    );
    p.text(
        egui::pos2(rect.left() + 25.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(12.0),
        TEXT_PRIMARY,
    );
    p.text(
        egui::pos2(rect.right() - 10.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        i18n::t(lang, state_key),
        egui::FontId::monospace(10.5),
        TEXT_MUTED,
    );
}

fn setting_toggle_row(ui: &mut egui::Ui, title: &str, subtitle: &str, value: &mut bool) -> bool {
    let mut changed = false;
    let text_w = (ui.available_width() - 54.0).max(120.0);
    ui.horizontal(|ui| {
        ui.allocate_ui(egui::vec2(text_w, 0.0), |ui| {
            ui.vertical(|ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(title)
                            .size(13.0)
                            .color(TEXT_PRIMARY),
                    )
                    .wrap(),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(subtitle)
                            .size(11.5)
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
            });
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if toggle_switch(ui, value).changed() {
                changed = true;
            }
        });
    });
    changed
}

/// Precision rectangular Tech Noir hardware switch (sharp 3px housing + sliding block).
fn toggle_switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let desired_size = egui::vec2(38.0, 20.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, egui::Sense::click());
    response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, "")
    });

    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
        let bg_off = if response.hovered() {
            BG_ELEVATED
        } else {
            BG_INPUT
        };
        let bg = egui::Color32::from_rgb(
            lerp_u8(bg_off.r(), ACCENT_TINT.r(), how_on),
            lerp_u8(bg_off.g(), ACCENT_TINT.g(), how_on),
            lerp_u8(bg_off.b(), ACCENT_TINT.b(), how_on),
        );
        let stroke_col = egui::Color32::from_rgb(
            lerp_u8(BORDER_ACTIVE.r(), ACCENT.r(), how_on),
            lerp_u8(BORDER_ACTIVE.g(), ACCENT.g(), how_on),
            lerp_u8(BORDER_ACTIVE.b(), ACCENT.b(), how_on),
        );
        ui.painter().rect(
            rect,
            egui::Rounding::same(3.0),
            bg,
            egui::Stroke::new(1.0_f32, stroke_col),
        );
        let knob_w = 14.0;
        let knob_h = 14.0;
        let left_x = rect.left() + 3.0;
        let right_x = rect.right() - 3.0 - knob_w;
        let x = egui::lerp(left_x..=right_x, how_on);
        let knob_rect = egui::Rect::from_min_size(
            egui::pos2(x, rect.center().y - knob_h * 0.5),
            egui::vec2(knob_w, knob_h),
        );
        let knob_col = egui::Color32::from_rgb(
            lerp_u8(TEXT_SECONDARY.r(), ACCENT.r(), how_on),
            lerp_u8(TEXT_SECONDARY.g(), ACCENT.g(), how_on),
            lerp_u8(TEXT_SECONDARY.b(), ACCENT.b(), how_on),
        );
        ui.painter()
            .rect_filled(knob_rect, egui::Rounding::same(2.0), knob_col);
    }

    response
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    ((a as f32) + ((b as f32) - (a as f32)) * t.clamp(0.0, 1.0)).round() as u8
}
