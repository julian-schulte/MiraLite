use crate::config::{AppConfig, DashboardView, Orientation};
use crate::device::ConnectionStatus;
use crate::plugins::bambulab::BambuState;
use crate::plugins::wow::{format_gold, WowState};
use eframe::egui;
use image::RgbaImage;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

pub struct MiraApp {
    config: AppConfig,
    config_tx: watch::Sender<AppConfig>,
    preview: Arc<Mutex<Option<RgbaImage>>>,
    preview_tex: Option<egui::TextureHandle>,
    status: Arc<Mutex<ConnectionStatus>>,
    bambu: watch::Receiver<BambuState>,
    wow: watch::Receiver<WowState>,
    active_view_live: Arc<Mutex<DashboardView>>,
    carousel_skip: Arc<AtomicU64>,
    allow_exit: Arc<AtomicBool>,
    _tray: Option<crate::tray::TrayHandle>,
    save_msg: Option<String>,
}

impl MiraApp {
    pub fn new(
        config: AppConfig,
        config_tx: watch::Sender<AppConfig>,
        preview: Arc<Mutex<Option<RgbaImage>>>,
        status: Arc<Mutex<ConnectionStatus>>,
        bambu: watch::Receiver<BambuState>,
        wow: watch::Receiver<WowState>,
        active_view_live: Arc<Mutex<DashboardView>>,
        carousel_skip: Arc<AtomicU64>,
        allow_exit: Arc<AtomicBool>,
        tray: Option<crate::tray::TrayHandle>,
    ) -> Self {
        Self {
            config,
            config_tx,
            preview,
            preview_tex: None,
            status,
            bambu,
            wow,
            active_view_live,
            carousel_skip,
            allow_exit,
            _tray: tray,
            save_msg: None,
        }
    }

    fn push_config(&mut self) {
        self.config.sanitize();
        let _ = self.config_tx.send(self.config.clone());
    }
}

impl eframe::App for MiraApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_exit.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        ctx.request_repaint_after(std::time::Duration::from_millis(500));

        if let Ok(guard) = self.preview.lock() {
            if let Some(img) = guard.as_ref() {
                let size = [img.width() as usize, img.height() as usize];
                let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                match &mut self.preview_tex {
                    Some(tex) => tex.set(color_img, egui::TextureOptions::LINEAR),
                    None => {
                        self.preview_tex =
                            Some(ctx.load_texture("d69_preview", color_img, egui::TextureOptions::LINEAR));
                    }
                }
            }
        }

        let dev_status = self.status.lock().map(|s| s.clone()).unwrap_or_default();
        let bambu_state = self.bambu.borrow().clone();
        let wow_state = self.wow.borrow().clone();
        let live_view = self
            .active_view_live
            .lock()
            .map(|v| *v)
            .unwrap_or(self.config.dashboard.active_view);

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("MiraLite — Mirabox D69 Controller");
                ui.horizontal(|ui| {
                    let badge = if dev_status.connected {
                        egui::RichText::new(format!(
                            "Verbunden: {} ({:04X}:{:04X}) • {} Frames",
                            dev_status.product, dev_status.vid, dev_status.pid, dev_status.frames_sent
                        ))
                        .color(egui::Color32::from_rgb(52, 211, 153))
                    } else {
                        egui::RichText::new(format!(
                            "Nicht verbunden{}",
                            dev_status
                                .last_error
                                .as_deref()
                                .map(|e| format!(" — {e}"))
                                .unwrap_or_default()
                        ))
                        .color(egui::Color32::from_rgb(251, 191, 36))
                    };
                    ui.label(badge);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new("Schließen (X) minimiert in den Infobereich")
                                .small()
                                .weak(),
                        );
                    });
                });

                ui.add_space(8.0);
                if let Some(tex) = &self.preview_tex {
                    let avail_w = ui.available_width().min(920.0);
                    let tex_size = tex.size_vec2();
                    let aspect = (tex_size.y / tex_size.x.max(1.0)).max(0.2);
                    let draw_w = if self.config.device.orientation == Orientation::Portrait {
                        220.0
                    } else {
                        avail_w
                    };
                    ui.image((tex.id(), egui::vec2(draw_w, draw_w * aspect)));
                }

                ui.add_space(12.0);
                ui.separator();
                ui.heading("Dashboard & Karussell");
                let mut dash_changed = false;
                ui.horizontal_wrapped(|ui| {
                    ui.label("Aktive Ansicht:");
                    for view in DashboardView::ALL {
                        dash_changed |= ui
                            .selectable_value(&mut self.config.dashboard.active_view, view, view.label_de())
                            .changed();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    dash_changed |= ui
                        .checkbox(&mut self.config.dashboard.carousel_enabled, "Karussell-Modus aktivieren")
                        .changed();
                    dash_changed |= ui
                        .add(
                            egui::Slider::new(&mut self.config.dashboard.carousel_interval_secs, 3..=120)
                                .text("Sekunden"),
                        )
                        .changed();
                    if self.config.dashboard.carousel_enabled && ui.button("Nächstes Dashboard →").clicked() {
                        self.carousel_skip.fetch_add(1, Ordering::Relaxed);
                    }
                    ui.label(
                        egui::RichText::new(format!("Live: {}", live_view.label_de()))
                            .color(egui::Color32::from_rgb(96, 165, 250)),
                    );
                });
                if self.config.dashboard.carousel_enabled {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Im Karussell:");
                        for view in DashboardView::ALL {
                            let mut included = self.config.dashboard.carousel_views.contains(&view);
                            if ui.checkbox(&mut included, view.label_de()).changed() {
                                if included {
                                    if !self.config.dashboard.carousel_views.contains(&view) {
                                        self.config.dashboard.carousel_views.push(view);
                                    }
                                } else if self.config.dashboard.carousel_views.len() > 1 {
                                    self.config.dashboard.carousel_views.retain(|v| *v != view);
                                }
                                dash_changed = true;
                            }
                        }
                    });
                }
                if dash_changed {
                    self.push_config();
                }

                ui.add_space(12.0);
                ui.separator();

                ui.columns(2, |cols| {
                    // Left column: Display & Background & Widgets
                    cols[0].heading("Display");
                    let mut changed = false;
                    changed |= cols[0]
                        .checkbox(&mut self.config.device.screen_on, "Bildschirm aktiv (Wake)")
                        .changed();
                    changed |= cols[0]
                        .add(egui::Slider::new(&mut self.config.device.brightness, 0..=100).text("Helligkeit %"))
                        .changed();
                    changed |= cols[0]
                        .add(egui::Slider::new(&mut self.config.device.fps, 1..=10).text("FPS"))
                        .changed();
                    changed |= cols[0]
                        .add(egui::Slider::new(&mut self.config.device.jpeg_quality, 30..=95).text("JPEG-Qualität"))
                        .changed();
                    changed |= cols[0]
                        .checkbox(
                            &mut self.config.device.rotate_landscape_for_hardware,
                            "Querformat für 480×1280 Panel drehen",
                        )
                        .changed();
                    cols[0].horizontal(|ui| {
                        ui.label("Ausrichtung:");
                        changed |= ui
                            .selectable_value(&mut self.config.device.orientation, Orientation::Landscape, "Quer (1280×480)")
                            .changed();
                        changed |= ui
                            .selectable_value(&mut self.config.device.orientation, Orientation::Portrait, "Hoch (480×1280)")
                            .changed();
                    });

                    cols[0].add_space(8.0);
                    cols[0].heading("Widgets");
                    changed |= cols[0].checkbox(&mut self.config.widgets.clock, "Uhrzeit & Datum").changed();
                    changed |= cols[0].checkbox(&mut self.config.widgets.weather, "Wetter").changed();
                    changed |= cols[0].checkbox(&mut self.config.widgets.sysmon, "System-Monitor").changed();
                    changed |= cols[0].checkbox(&mut self.config.widgets.media, "Medienwiedergabe").changed();
                    changed |= cols[0].checkbox(&mut self.config.widgets.bambulab, "Bambu Lab X2D").changed();

                    cols[0].add_space(8.0);
                    cols[0].heading("Hintergrund (PNG/JPG/GIF)");
                    cols[0].horizontal(|ui| {
                        if ui.button("Datei wählen…").clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("Bilder/GIF", &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
                                .pick_file()
                            {
                                self.config.background.image_path = Some(path);
                                changed = true;
                            }
                        }
                        if ui.button("Entfernen").clicked() {
                            self.config.background.image_path = None;
                            changed = true;
                        }
                    });
                    if let Some(p) = &self.config.background.image_path {
                        cols[0].label(p.display().to_string());
                    }
                    changed |= cols[0]
                        .add(egui::Slider::new(&mut self.config.background.dim_opacity, 0.0..=0.95).text("Abdunklung"))
                        .changed();

                    // Right column: Weather & Bambu Lab X2D
                    cols[1].heading("Wetter (Open-Meteo, ohne API-Key)");
                    changed |= cols[1]
                        .text_edit_singleline(&mut self.config.weather.city)
                        .changed();

                    cols[1].add_space(12.0);
                    cols[1].heading("Bambu Lab X2D (LAN MQTT)");
                    changed |= cols[1]
                        .checkbox(&mut self.config.bambulab.enabled, "Plugin aktivieren")
                        .changed();

                    egui::Grid::new("bambu_grid")
                        .num_columns(2)
                        .spacing([8.0, 6.0])
                        .show(&mut cols[1], |ui| {
                            ui.label("Name:");
                            changed |= ui.text_edit_singleline(&mut self.config.bambulab.printer_name).changed();
                            ui.end_row();
                            ui.label("Drucker-IP:");
                            changed |= ui.text_edit_singleline(&mut self.config.bambulab.ip).changed();
                            ui.end_row();
                            ui.label("Seriennummer:");
                            changed |= ui.text_edit_singleline(&mut self.config.bambulab.serial).changed();
                            ui.end_row();
                            ui.label("Access Code:");
                            changed |= ui
                                .add(egui::TextEdit::singleline(&mut self.config.bambulab.access_code).password(true))
                                .changed();
                            ui.end_row();
                        });

                    let bcol = if bambu_state.connected {
                        egui::Color32::from_rgb(52, 211, 153)
                    } else {
                        egui::Color32::from_rgb(148, 163, 184)
                    };
                    cols[1].label(
                        egui::RichText::new(format!(
                            "Status: {} ({}%)",
                            bambu_state.status_label_de(),
                            bambu_state.mc_percent
                        ))
                        .color(bcol),
                    );
                    if let Some(err) = &bambu_state.last_error {
                        cols[1].label(egui::RichText::new(err).small().color(egui::Color32::from_rgb(251, 191, 36)));
                    }

                    cols[1].add_space(12.0);
                    cols[1].heading("World of Warcraft (Forever)");
                    changed |= cols[1]
                        .checkbox(&mut self.config.wow.enabled, "WoW-Plugin aktivieren")
                        .changed();
                    changed |= cols[1]
                        .checkbox(
                            &mut self.config.wow.pixel_bridge_enabled,
                            "Live Pixel-Bridge (24×4px oben links)",
                        )
                        .changed();
                    cols[1].horizontal(|ui| {
                        ui.label("SavedVariables:");
                        changed |= ui
                            .text_edit_singleline(&mut self.config.wow.saved_variables_path)
                            .changed();
                        if ui.button("…").clicked() {
                            if let Some(p) = rfd::FileDialog::new()
                                .add_filter("Lua", &["lua"])
                                .pick_file()
                            {
                                self.config.wow.saved_variables_path = p.display().to_string();
                                changed = true;
                            }
                        }
                    });
                    cols[1].label(
                        egui::RichText::new(format!(
                            "Status: {} | {} | Taschen: {}/{}",
                            wow_state.source.badge_label(),
                            format_gold(wow_state.money_copper),
                            wow_state.bag_free,
                            wow_state.bag_total
                        ))
                        .color(egui::Color32::from_rgb(250, 204, 21)),
                    );

                    if changed {
                        self.push_config();
                    }
                });

                ui.add_space(12.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Einstellungen speichern").clicked() {
                        match self.config.save() {
                            Ok(()) => {
                                self.save_msg = Some(format!("Gespeichert: {}", AppConfig::config_path().display()));
                            }
                            Err(e) => {
                                self.save_msg = Some(format!("Fehler: {e}"));
                            }
                        }
                    }
                    if let Some(msg) = &self.save_msg {
                        ui.label(msg);
                    }
                });
            });
        });
    }
}
