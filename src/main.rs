mod autostart;
mod config;
mod device;
mod editor;
mod i18n;
mod plugins;
mod profiles;
mod renderer;
mod secrets;
mod themes;
mod tray;
mod ui;

use anyhow::Result;
use config::{AppConfig, ImageFit, WidgetKind};
use device::display::{DisplayBackend, DisplayModel, DisplayResolutionPreset};
use device::web::WebServerStatus;
use device::{ConnectionStatus, D69Device};
use image::RgbaImage;
use plugins::background::{BackgroundSource, WidgetImageStore};
use plugins::bambulab::{run_bambu_loop, BambuState};
use plugins::clock::ClockState;
use plugins::media::{poll_media, MediaState};
use plugins::sysmon::{SysmonCollector, SysmonState};
use plugins::weather::{fetch_weather, WeatherState};
use plugins::wow::{WowCollector, WowState};
use plugins::DashboardSnapshot;
use renderer::DashboardRenderer;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--probe") {
        return run_probe();
    }

    let (profile_store, config) = profiles::ProfileStore::load_or_init();

    if args.iter().any(|a| a == "--test-frame") {
        let use_mv = args.iter().any(|a| a == "--mv");
        return run_test_frame(&config, use_mv);
    }

    if args.iter().any(|a| a == "--diag") {
        return run_diag(&config);
    }

    if let Some(pos) = args.iter().position(|a| a == "--test-logo") {
        let logo_path = args
            .get(pos + 1)
            .map(String::as_str)
            .ok_or_else(|| anyhow::anyhow!("Usage: miralite --test-logo <path-to-480x1280.jpg>"))?;
        return run_test_logo(&config, logo_path);
    }

    if let Some(pos) = args.iter().position(|a| a == "--render-preview") {
        let out_dir = args
            .get(pos + 1)
            .map(String::as_str)
            .ok_or_else(|| anyhow::anyhow!("Usage: miralite --render-preview <output-dir>"))?;
        return run_render_preview(&config, out_dir);
    }

    if let Some(pos) = args.iter().position(|a| a == "--render-theme-previews") {
        let out_dir = args
            .get(pos + 1)
            .map(String::as_str)
            .ok_or_else(|| anyhow::anyhow!("Usage: miralite --render-theme-previews <output-dir>"))?;
        return run_render_theme_previews(&config, out_dir);
    }

    if let Some(pos) = args.iter().position(|a| a == "--render-display-previews") {
        let out_dir = args
            .get(pos + 1)
            .map(String::as_str)
            .ok_or_else(|| anyhow::anyhow!("Usage: miralite --render-display-previews <output-dir>"))?;
        return run_render_display_previews(&config, out_dir);
    }

    if args.iter().any(|a| a == "--probe-modes") {
        return run_probe_modes(&config);
    }

    let headless = args.iter().any(|a| a == "--headless");
    let start_minimized = args.iter().any(|a| a == "--minimized");

    let (config_tx, config_rx) = watch::channel(config.clone());
    let (weather_tx, weather_rx) = watch::channel(WeatherState {
        city: config.weather.city.clone(),
        ..Default::default()
    });
    let (media_tx, media_rx) = watch::channel(MediaState::default());
    let (bambu_tx, bambu_rx) = watch::channel(BambuState {
        printer_name: config.bambulab.printer_name.clone(),
        ..Default::default()
    });
    let (wow_tx, wow_rx) = watch::channel(WowState::default());
    let (sysmon_tx, sysmon_rx) = watch::channel(SysmonState::default());
    let preview: Arc<Mutex<Option<(u64, Arc<RgbaImage>)>>> = Arc::new(Mutex::new(None));
    let status: Arc<Mutex<ConnectionStatus>> = Arc::new(Mutex::new(ConnectionStatus::default()));
    let web_status: Arc<Mutex<WebServerStatus>> = Arc::new(Mutex::new(WebServerStatus::default()));
    let (web_frame_tx, web_frame_rx) = watch::channel(Arc::new(Vec::<u8>::new()));
    let active_page_live: Arc<Mutex<u64>> = Arc::new(Mutex::new(config.editor.active_page_id));
    let carousel_skip = Arc::new(AtomicU64::new(0));

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    // Local Browser/Tablet MJPEG live display server (runs only when WebDisplay model is selected)
    rt.spawn({
        let cfg_r = config_rx.clone();
        let st_w = Arc::clone(&web_status);
        async move {
            device::web::spawn_web_display_task(cfg_r, web_frame_rx, st_w);
        }
    });

    // Weather background task
    {
        let mut cfg_r = config_rx.clone();
        let w_tx = weather_tx.clone();
        rt.spawn(async move {
            loop {
                let cfg = cfg_r.borrow().clone();
                if cfg.widgets.weather {
                    match fetch_weather(&cfg.weather.city, cfg.weather.latitude, cfg.weather.longitude).await {
                        Ok(w) => {
                            let _ = w_tx.send(w);
                        }
                        Err(err) => {
                            let mut cur = w_tx.borrow().clone();
                            cur.city = cfg.weather.city.clone();
                            cur.last_error = Some(err.to_string());
                            let _ = w_tx.send(cur);
                        }
                    }
                }
                let wait = Duration::from_secs(cfg.weather.refresh_minutes.max(5) * 60);
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = cfg_r.changed() => {}
                }
            }
        });
    }

    // Media polling background task
    {
        let mut cfg_r = config_rx.clone();
        rt.spawn(async move {
            loop {
                let enabled = cfg_r.borrow().widgets.media;
                if enabled {
                    let st = tokio::task::spawn_blocking(poll_media).await.unwrap_or_default();
                    let _ = media_tx.send(st);
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(3)) => {}
                    _ = cfg_r.changed() => {}
                }
            }
        });
    }

    // Bambu Lab X2D LAN MQTT supervisor task (restarts whenever config changes)
    {
        let mut cfg_r = config_rx.clone();
        let b_tx = bambu_tx.clone();
        rt.spawn(async move {
            let mut last_cfg = cfg_r.borrow().bambulab.clone();
            let (mut stop_tx, stop_rx) = watch::channel(false);
            let mut handle = tokio::spawn(run_bambu_loop(last_cfg.clone(), b_tx.clone(), stop_rx));

            while cfg_r.changed().await.is_ok() {
                let next = cfg_r.borrow().bambulab.clone();
                if next.enabled != last_cfg.enabled
                    || next.ip != last_cfg.ip
                    || next.serial != last_cfg.serial
                    || next.access_code != last_cfg.access_code
                    || next.printer_name != last_cfg.printer_name
                {
                    let _ = stop_tx.send(true);
                    let _ = handle.await;
                    last_cfg = next;
                    let (new_stop_tx, new_stop_rx) = watch::channel(false);
                    stop_tx = new_stop_tx;
                    handle = tokio::spawn(run_bambu_loop(last_cfg.clone(), b_tx.clone(), new_stop_rx));
                }
            }
            let _ = stop_tx.send(true);
        });
    }

    // WoW Forever telemetry background task (SavedVariables + optional live pixel bridge)
    {
        let mut cfg_r = config_rx.clone();
        let w_tx = wow_tx.clone();
        rt.spawn(async move {
            let mut collector = WowCollector::default();
            loop {
                let wcfg = cfg_r.borrow().wow.clone();
                if wcfg.enabled {
                    let st = collector.poll(&wcfg.saved_variables_path, wcfg.pixel_bridge_enabled);
                    let _ = w_tx.send(st);
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                    _ = cfg_r.changed() => {}
                }
            }
        });
    }

    // Dedicated background sysmon thread so WMI temperature sensors & nvidia-smi NEVER stall rendering
    {
        let s_tx = sysmon_tx.clone();
        std::thread::spawn(move || {
            let mut collector = SysmonCollector::new();
            loop {
                let sample = collector.sample();
                if s_tx.send(sample).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }

    // Dedicated render + display output thread
    let preview_w = Arc::clone(&preview);
    let status_w = Arc::clone(&status);
    let web_status_w = Arc::clone(&web_status);
    let active_page_w = Arc::clone(&active_page_live);
    let skip_w = Arc::clone(&carousel_skip);
    let cfg_r = config_rx.clone();
    std::thread::spawn(move || {
        render_and_send_loop(
            cfg_r,
            sysmon_rx,
            weather_rx,
            media_rx,
            bambu_rx,
            wow_rx,
            preview_w,
            status_w,
            web_frame_tx,
            web_status_w,
            active_page_w,
            skip_w,
        );
    });

    if headless {
        tracing::info!("Running in headless mode. Press Ctrl+C to exit.");
        rt.block_on(async {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        });
    }

    let (icon_rgba, icon_w, icon_h) = tray::generate_icon_rgba();
    let allow_exit = Arc::new(AtomicBool::new(false));
    let allow_exit_ui = Arc::clone(&allow_exit);
    let carousel_skip_ui = Arc::clone(&carousel_skip);
    let rt_handle = rt.handle().clone();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([980.0, 620.0])
            .with_visible(!start_minimized)
            .with_title("MiraLite")
            .with_icon(Arc::new(egui::IconData {
                rgba: icon_rgba,
                width: icon_w,
                height: icon_h,
            })),
        ..Default::default()
    };

    eframe::run_native(
        "MiraLite",
        native_options,
        Box::new(move |cc| {
            ui::configure_theme(&cc.egui_ctx);
            let tray_handle = match tray::init_tray(
                cc.egui_ctx.clone(),
                Arc::clone(&allow_exit_ui),
                Arc::clone(&carousel_skip_ui),
                config.general.language,
            ) {
                Ok(h) => Some(h),
                Err(e) => {
                    tracing::warn!("System tray unavailable: {e}");
                    None
                }
            };
            Ok(Box::new(ui::MiraApp::new(
                profile_store,
                config,
                config_tx,
                preview,
                status,
                web_status,
                weather_tx.subscribe(),
                bambu_rx_for_ui(&bambu_tx),
                wow_tx.subscribe(),
                active_page_live,
                carousel_skip,
                allow_exit_ui,
                tray_handle,
                rt_handle,
            )))
        }),
    )
    .map_err(|e| anyhow::anyhow!("GUI error: {e}"))?;

    Ok(())
}

fn bambu_rx_for_ui(tx: &watch::Sender<BambuState>) -> watch::Receiver<BambuState> {
    tx.subscribe()
}

fn build_demo_snapshot(cfg: &AppConfig, mut sysmon: plugins::sysmon::SysmonState) -> DashboardSnapshot {
    if sysmon.cpu_history.len() < 8 {
        sysmon.cpu_history = vec![
            24.0, 28.0, 31.0, 27.0, 35.0, 42.0, 38.0, 46.0, 52.0, 49.0, 44.0, 39.0, 41.0, 55.0,
            61.0, 58.0, 47.0, 43.0, 36.0, 33.0, 38.0, 45.0, 48.0, 42.0,
        ];
        if sysmon.cpu_usage < 1.0 {
            sysmon.cpu_usage = 42.0;
        }
    }
    if sysmon.cpu_temp.is_none() {
        sysmon.cpu_temp = Some(54.0);
    }
    if sysmon.gpu_usage.is_none() {
        sysmon.gpu_usage = Some(31.0);
        sysmon.gpu_temp = Some(48.0);
    }
    if sysmon.net_down_kbps < 1.0 {
        sysmon.net_down_kbps = 14_848.0;
        sysmon.net_up_kbps = 1_640.0;
    }
    DashboardSnapshot {
        clock: ClockState::now(),
        sysmon,
        weather: WeatherState {
            city: if cfg.weather.city.trim().is_empty() {
                "Berlin".to_string()
            } else {
                cfg.weather.city.clone()
            },
            temperature_c: Some(14.5),
            humidity_pct: Some(62),
            wind_kmh: Some(11.0),
            weather_code: Some(1),
            last_error: None,
        },
        media: MediaState {
            title: "Midnight City".to_string(),
            artist: "M83".to_string(),
            is_playing: true,
        },
        bambulab: BambuState {
            printer_name: if cfg.bambulab.printer_name.trim().is_empty() {
                "Bambu Lab X2D".to_string()
            } else {
                cfg.bambulab.printer_name.clone()
            },
            connected: true,
            gcode_state: "RUNNING".to_string(),
            subtask_name: "MiraLite_DeskStand_v2.3mf".to_string(),
            mc_percent: 68,
            remaining_minutes: 34,
            layer_num: 142,
            total_layer_num: 210,
            nozzle_temp: 220.4,
            nozzle_target: 220.0,
            nozzle_temp_2: Some(185.0),
            bed_temp: 55.1,
            bed_target: 55.0,
            chamber_temp: Some(37.5),
            ams_active_tray: Some("AMS #2".to_string()),
            last_error: None,
        },
        wow: WowState {
            source: plugins::wow::WowDataSource::LivePixel,
            char_name: "Thrallor".to_string(),
            realm: "Forever EU".to_string(),
            class_name: "WARRIOR".to_string(),
            level: 60,
            zone: "Stranglethorn Vale".to_string(),
            sub_zone: "Booty Bay".to_string(),
            money_copper: 14_825_400,
            session_start_copper: 14_350_000.into(),
            bag_free: 18,
            bag_total: 76,
            durability_pct: 91,
            item_level: 72,
            has_mail: true,
            in_combat: false,
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn render_and_send_loop(
    mut cfg_rx: watch::Receiver<AppConfig>,
    mut sysmon_rx: watch::Receiver<SysmonState>,
    mut weather_rx: watch::Receiver<WeatherState>,
    mut media_rx: watch::Receiver<MediaState>,
    mut bambu_rx: watch::Receiver<BambuState>,
    mut wow_rx: watch::Receiver<WowState>,
    preview: Arc<Mutex<Option<(u64, Arc<RgbaImage>)>>>,
    status: Arc<Mutex<ConnectionStatus>>,
    web_frame_tx: watch::Sender<Arc<Vec<u8>>>,
    web_status: Arc<Mutex<WebServerStatus>>,
    active_page_live: Arc<Mutex<u64>>,
    carousel_skip: Arc<AtomicU64>,
) {
    let renderer = DashboardRenderer::new();
    let mut bg = BackgroundSource::default();
    let mut widget_images = WidgetImageStore::default();
    let mut backend: Option<Box<dyn DisplayBackend>> = None;
    let mut active_backend_key: Option<(DisplayModel, Option<u16>, Option<u16>, String)> = None;
    let mut last_reconnect = Instant::now() - Duration::from_secs(10);
    let mut last_brightness: Option<u8> = None;
    let mut last_screen_on: Option<bool> = None;
    let mut frames_sent: u64 = 0;
    let mut preview_gen: u64 = 0;
    let mut last_canvas: Option<Arc<RgbaImage>> = None;
    let mut last_page_id: u64 = u64::MAX;
    let mut last_indicator: Option<(usize, usize)> = None;
    let mut last_clock_sec = String::new();
    let mut last_bg_frame_idx: usize = usize::MAX;
    let mut last_widget_anim_sig: Vec<(u64, usize)> = Vec::new();
    let mut carousel_index: usize = 0;
    let mut last_carousel_switch = Instant::now();
    let mut last_skip_seen = carousel_skip.load(Ordering::Relaxed);
    let mut last_hid_push = Instant::now() - Duration::from_secs(10);
    let mut last_web_idle_encode = Instant::now() - Duration::from_secs(10);

    loop {
        let cfg_changed = cfg_rx.has_changed().unwrap_or(false);
        let mut cfg = cfg_rx.borrow_and_update().clone();
        cfg.editor.ensure_pages(cfg.bambulab.enabled);
        let (cw, ch) = cfg.device.canvas_size();
        bg.ensure_loaded(cfg.background.image_path.as_deref(), cw, ch);

        let (page_to_render, indicator) = if cfg.dashboard.carousel_enabled {
            let mut eligible: Vec<usize> = cfg
                .editor
                .pages
                .iter()
                .enumerate()
                .filter(|(_, p)| p.in_carousel && p.is_available(&cfg))
                .map(|(i, _)| i)
                .collect();
            if eligible.is_empty() {
                eligible.push(0);
            }
            if carousel_index >= eligible.len() {
                carousel_index = 0;
            }
            let skip_now = carousel_skip.load(Ordering::Relaxed);
            if skip_now != last_skip_seen {
                last_skip_seen = skip_now;
                carousel_index = (carousel_index + 1) % eligible.len();
                last_carousel_switch = Instant::now();
            } else if eligible.len() > 1
                && last_carousel_switch.elapsed()
                    >= Duration::from_secs(cfg.dashboard.carousel_interval_secs.max(3))
            {
                carousel_index = (carousel_index + 1) % eligible.len();
                last_carousel_switch = Instant::now();
            }
            let page = cfg.editor.pages[eligible[carousel_index]].clone();
            (page, Some((carousel_index, eligible.len())))
        } else {
            last_carousel_switch = Instant::now();
            (cfg.editor.active_page().clone(), None)
        };

        if let Ok(mut id_guard) = active_page_live.lock() {
            *id_guard = page_to_render.id;
        }

        // Resolve static images and animated GIF frames for all Image widgets on this page
        let mut widget_frames = std::collections::HashMap::new();
        let mut used_keys = std::collections::HashSet::new();
        let mut widget_anim_sig: Vec<(u64, usize)> = Vec::new();
        let (cols, rows) = editor::grid_dims(cfg.device.orientation);
        let cell_w = (cw as f32 - 20.0) / cols as f32;
        let cell_h = (ch as f32 - 20.0) / rows as f32;
        for inst in page_to_render.widgets_for(cfg.device.orientation) {
            if inst.kind == WidgetKind::Image {
                if let Some(path) = &inst.image_path {
                    let iw = ((inst.w as f32 * cell_w).round() as u32).saturating_sub(2).max(1);
                    let ih = ((inst.h as f32 * cell_h).round() as u32).saturating_sub(2).max(1);
                    let contain = inst.image_fit == ImageFit::Contain;
                    if let Some((frame, fidx)) =
                        widget_images.resolve_frame(path, iw, ih, contain, &mut used_keys)
                    {
                        widget_anim_sig.push((inst.id, fidx));
                        widget_frames.insert(inst.id, frame);
                    }
                }
            }
        }
        widget_images.retain_only(&used_keys);

        let _ = bg.current_frame();
        let bg_frame_idx = bg.current_frame_index();
        let sysmon_refreshed = sysmon_rx.has_changed().unwrap_or(false);
        let clock_now = ClockState::now();
        let weather_changed = weather_rx.has_changed().unwrap_or(false);
        let media_changed = media_rx.has_changed().unwrap_or(false);
        let bambu_changed = bambu_rx.has_changed().unwrap_or(false);
        let wow_changed = wow_rx.has_changed().unwrap_or(false);

        let needs_render = last_canvas.is_none()
            || cfg_changed
            || sysmon_refreshed
            || weather_changed
            || media_changed
            || bambu_changed
            || wow_changed
            || page_to_render.id != last_page_id
            || indicator != last_indicator
            || clock_now.seconds_str != last_clock_sec
            || bg_frame_idx != last_bg_frame_idx
            || widget_anim_sig != last_widget_anim_sig;

        let canvas = if needs_render {
            let sysmon_state = sysmon_rx.borrow_and_update().clone();
            let snap = if cfg.general.demo_mode {
                build_demo_snapshot(&cfg, sysmon_state)
            } else {
                DashboardSnapshot {
                    clock: clock_now.clone(),
                    sysmon: sysmon_state,
                    weather: weather_rx.borrow_and_update().clone(),
                    media: media_rx.borrow_and_update().clone(),
                    bambulab: bambu_rx.borrow_and_update().clone(),
                    wow: wow_rx.borrow_and_update().clone(),
                }
            };

            let rendered = Arc::new(renderer.render_page(
                &cfg,
                &snap,
                bg.current_frame(),
                &page_to_render,
                &widget_frames,
                indicator,
            ));
            preview_gen = preview_gen.wrapping_add(1);
            if let Ok(mut guard) = preview.lock() {
                *guard = Some((preview_gen, Arc::clone(&rendered)));
            }
            last_page_id = page_to_render.id;
            last_indicator = indicator;
            last_clock_sec = clock_now.seconds_str;
            last_bg_frame_idx = bg_frame_idx;
            last_widget_anim_sig = widget_anim_sig;
            last_canvas = Some(Arc::clone(&rendered));
            rendered
        } else {
            Arc::clone(last_canvas.as_ref().expect("last_canvas initialized"))
        };

        // Drop active hardware handle immediately if display model / port / VID / PID changed
        let desired_key = (
            cfg.device.model,
            cfg.device.vid,
            cfg.device.pid,
            cfg.device.serial_port.clone(),
        );
        if active_backend_key.as_ref() != Some(&desired_key) {
            backend = None;
            active_backend_key = Some(desired_key);
            last_reconnect = Instant::now() - Duration::from_secs(10);
            last_brightness = None;
            last_screen_on = None;
        }

        match cfg.device.model {
            DisplayModel::WebDisplay => {
                let viewers_now = web_status.lock().map(|s| s.viewers).unwrap_or(0);
                // Re-encode JPEG only when a new visual frame was rendered
                if needs_render
                    && (viewers_now > 0 || last_web_idle_encode.elapsed() >= Duration::from_secs(1))
                {
                    last_web_idle_encode = Instant::now();
                    if let Ok(jpeg) = renderer.encode_jpeg_for_web(&canvas, cfg.device.jpeg_quality) {
                        let _ = web_frame_tx.send(Arc::new(jpeg));
                        frames_sent += 1;
                    }
                }
                if let (Ok(mut st), Ok(wst)) = (status.lock(), web_status.lock()) {
                    st.connected = wst.running;
                    st.product = if wst.running {
                        format!("Web Stream ({})", wst.bind_addr)
                    } else {
                        "Browser / Tablet".to_string()
                    };
                    st.serial = format!("{} viewer(s)", wst.viewers);
                    st.frames_sent = frames_sent;
                    st.last_error = wst.last_error.clone();
                }
            }
            DisplayModel::MonitorWindow => {
                if needs_render && cfg.device.monitor_window_open {
                    frames_sent += 1;
                }
                if let Ok(mut st) = status.lock() {
                    st.connected = cfg.device.monitor_window_open;
                    st.product = format!("HDMI / Monitor ({cw}x{ch})");
                    st.serial = if cfg.device.monitor_fullscreen {
                        "Fullscreen".to_string()
                    } else {
                        "Borderless".to_string()
                    };
                    st.frames_sent = frames_sent;
                    st.last_error = None;
                }
            }
            DisplayModel::MiraboxD69 | DisplayModel::Turing35 | DisplayModel::Turing88 => {
                // Connect / reconnect hardware display backend
                if backend.is_none() && last_reconnect.elapsed() >= Duration::from_secs(3) {
                    last_reconnect = Instant::now();
                    match device::open_hardware_backend(&cfg) {
                        Ok(Some(d)) => {
                            let s = d.summary();
                            tracing::info!(
                                "Connected {:?}: {} ({:04X}:{:04X}) ser={}",
                                cfg.device.model,
                                s.product,
                                s.vid,
                                s.pid,
                                s.serial
                            );
                            last_brightness = None;
                            last_screen_on = None;
                            backend = Some(d);
                        }
                        Ok(None) => {}
                        Err(e) => {
                            if let Ok(mut st) = status.lock() {
                                st.connected = false;
                                st.product = cfg.device.model.profile().short_name.to_string();
                                st.last_error = Some(e.to_string());
                            }
                        }
                    }
                }

                if let Some(d) = backend.as_mut() {
                    let mut failed = None;

                    if last_screen_on != Some(cfg.device.screen_on) {
                        let res = if cfg.device.screen_on { d.wake() } else { d.sleep() };
                        if let Err(e) = res {
                            failed = Some(e.to_string());
                        } else {
                            last_screen_on = Some(cfg.device.screen_on);
                        }
                    }

                    if failed.is_none() && last_brightness != Some(cfg.device.brightness) {
                        if let Err(e) = d.set_brightness(cfg.device.brightness) {
                            failed = Some(e.to_string());
                        } else {
                            last_brightness = Some(cfg.device.brightness);
                        }
                    }

                    if failed.is_none() {
                        if let Err(e) = d.heartbeat_if_due() {
                            failed = Some(e.to_string());
                        }
                    }

                    let max_fps = cfg.device.model.profile().max_fps;
                    let hid_interval =
                        Duration::from_millis((1000 / u64::from(cfg.device.fps.clamp(1, max_fps))).max(16));
                    if failed.is_none()
                        && cfg.device.screen_on
                        && last_hid_push.elapsed() >= hid_interval
                    {
                        last_hid_push = Instant::now();
                        if let Err(e) = d.send_frame(&canvas, &cfg, &renderer) {
                            failed = Some(e.to_string());
                        } else {
                            frames_sent += 1;
                        }
                    }

                    let s = d.summary().clone();
                    if let Ok(mut st) = status.lock() {
                        st.vid = s.vid;
                        st.pid = s.pid;
                        st.product = s.product;
                        st.serial = s.serial;
                        st.frames_sent = frames_sent;
                        if let Some(err) = &failed {
                            st.connected = false;
                            st.last_error = Some(err.clone());
                        } else {
                            st.connected = true;
                            st.last_error = None;
                        }
                    }

                    if failed.is_some() {
                        backend = None;
                    }
                }
            }
        }

        let max_fps = cfg.device.model.profile().max_fps;
        let eff_fps = cfg.device.fps.clamp(1, max_fps);
        let interval_ms = (1000 / u64::from(eff_fps)).clamp(33, 50);
        std::thread::sleep(Duration::from_millis(interval_ms));
    }
}

fn run_probe() -> Result<()> {
    let devices = device::list_hid_devices()?;
    println!("Found {} HID device(s):", devices.len());
    for d in &devices {
        let marker = if d.vid == device::protocol::DEFAULT_VID && d.pid == device::protocol::DEFAULT_PID {
            "  <-- MIRABOX D69"
        } else {
            ""
        };
        println!(
            "  VID={:04X} PID={:04X} UP={:04X} U={:04X} IF={:2} | Mfg='{}' Prod='{}' Ser='{}'{}",
            d.vid, d.pid, d.usage_page, d.usage, d.interface_number, d.manufacturer, d.product, d.serial, marker
        );
    }
    Ok(())
}

fn run_test_frame(cfg: &AppConfig, use_mv: bool) -> Result<()> {
    let dev = D69Device::open(cfg.device.vid, cfg.device.pid)?;
    println!(
        "Opened D69: {} ({:04X}:{:04X}) ser={}",
        dev.summary.product, dev.summary.vid, dev.summary.pid, dev.summary.serial
    );
    dev.set_brightness(cfg.device.brightness)?;

    let mut sysmon = SysmonCollector::new();
    std::thread::sleep(Duration::from_millis(250));
    let snap = DashboardSnapshot {
        clock: ClockState::now(),
        sysmon: sysmon.sample(),
        weather: WeatherState {
            city: cfg.weather.city.clone(),
            temperature_c: Some(12.3),
            humidity_pct: Some(68),
            wind_kmh: Some(14.0),
            weather_code: Some(1),
            last_error: None,
        },
        media: MediaState {
            title: "Test Frame OK".to_string(),
            artist: "MiraLite (Rust)".to_string(),
            is_playing: true,
        },
        bambulab: BambuState {
            printer_name: cfg.bambulab.printer_name.clone(),
            connected: true,
            gcode_state: "RUNNING".to_string(),
            subtask_name: "Demo_X2D.3mf".to_string(),
            mc_percent: 42,
            remaining_minutes: 37,
            layer_num: 84,
            total_layer_num: 200,
            nozzle_temp: 220.0,
            nozzle_target: 220.0,
            nozzle_temp_2: Some(180.0),
            bed_temp: 55.0,
            bed_target: 55.0,
            chamber_temp: Some(36.0),
            ams_active_tray: Some("AMS #1".to_string()),
            last_error: None,
        },
        wow: WowState::default(),
    };

    let renderer = DashboardRenderer::new();
    let canvas = renderer.render_canvas(cfg, &snap, None, cfg.dashboard.active_view, None);
    let (jpeg, w, h) = renderer.encode_for_hardware(&canvas, cfg)?;

    if use_mv {
        println!("Mode: Test 3 (SCREEN(1) + M_V, {} bytes, {}x{}) ...", jpeg.len(), w, h);
        dev.set_screen_mode(true)?;
        let mv_pkts = device::protocol::build_mv_packets(
            &jpeg,
            device::protocol::D69_SCREEN_TARGET_ID,
            w,
            h,
        );
        dev.write_packets(&mv_pkts)?;
        log_reply("M_V(0xB1)", dev.read_reply(250));
    } else {
        println!("Mode: Test 2 (SCREEN(0) + SET(0) + DRA(0xB1) + STP, {} bytes, {}x{}) ...", jpeg.len(), w, h);
        dev.set_screen_mode(false)?;
        dev.set_status(0)?;
        dev.send_jpeg_frame_raw(&jpeg, device::protocol::D69_SCREEN_TARGET_ID, w, h, true)?;
        log_reply("DRA(0xB1)+STP", dev.read_reply(250));
    }

    println!("Holding keepalive heartbeat for 5s ...");
    for _ in 0..5 {
        std::thread::sleep(Duration::from_secs(1));
        let _ = dev.heartbeat();
    }
    println!("Done! Check your D69 display.");
    Ok(())
}

fn run_test_logo(cfg: &AppConfig, logo_path: &str) -> Result<()> {
    let jpeg = std::fs::read(logo_path)?;
    let dev = D69Device::open(cfg.device.vid, cfg.device.pid)?;
    println!(
        "Opened D69: {} ({:04X}:{:04X}) ser={}",
        dev.summary.product, dev.summary.vid, dev.summary.pid, dev.summary.serial
    );
    dev.handshake()?;
    dev.wake()?;
    dev.set_screen_mode(true)?;
    std::thread::sleep(Duration::from_millis(150));

    println!("1) Sending vendor logoCrossD69.jpg ({} bytes) with target=0xB1, w=0, h=0, no STP ...", jpeg.len());
    dev.send_jpeg_frame_raw(&jpeg, device::protocol::D69_SCREEN_TARGET_ID, 0, 0, false)?;
    log_reply("logo(0x0)", dev.read_reply(250));
    std::thread::sleep(Duration::from_millis(2000));

    println!("2) Sending vendor logoCrossD69.jpg ({} bytes) with target=0xB1, w=480, h=1280, no STP ...", jpeg.len());
    dev.send_jpeg_frame_raw(&jpeg, device::protocol::D69_SCREEN_TARGET_ID, 480, 1280, false)?;
    log_reply("logo(480x1280)", dev.read_reply(250));
    println!("Done! Check your D69 display.");
    Ok(())
}

fn run_diag(cfg: &AppConfig) -> Result<()> {
    let dev = D69Device::open(cfg.device.vid, cfg.device.pid)?;
    println!(
        "=== D69 DIAG: {} ({:04X}:{:04X}) ser={} ===",
        dev.summary.product, dev.summary.vid, dev.summary.pid, dev.summary.serial
    );

    println!("1) Sending HAN handshake ...");
    dev.handshake()?;
    log_reply("HAN", dev.read_reply(150));

    println!("2) Sending CRT\\0\\0CONNECT heartbeat ...");
    dev.heartbeat()?;
    log_reply("CONNECT", dev.read_reply(150));

    println!("3) Sending CRT\\0\\0DIS\\0\\0\\x01 wake ...");
    dev.wake()?;
    log_reply("DIS", dev.read_reply(150));

    println!("4) Sending CRT\\0\\0SET\\0\\0\\0\\x01 status ...");
    dev.set_status(1)?;
    log_reply("SET(1)", dev.read_reply(150));

    println!("5) Sending CRT\\0\\0SCREEN\\x01 extended mode ...");
    dev.set_screen_mode(true)?;
    log_reply("SCREEN(1)", dev.read_reply(150));

    println!("6) Brightness blink test: 10% -> wait 1.2s -> 90% ...");
    dev.set_brightness(10)?;
    log_reply("LIG(10)", dev.read_reply(150));
    std::thread::sleep(Duration::from_millis(1200));
    dev.set_brightness(90)?;
    log_reply("LIG(90)", dev.read_reply(150));

    let mut sysmon = SysmonCollector::new();
    std::thread::sleep(Duration::from_millis(250));
    let snap = DashboardSnapshot {
        clock: ClockState::now(),
        sysmon: sysmon.sample(),
        weather: WeatherState {
            city: cfg.weather.city.clone(),
            temperature_c: Some(12.3),
            humidity_pct: Some(68),
            wind_kmh: Some(14.0),
            weather_code: Some(1),
            last_error: None,
        },
        media: MediaState {
            title: "DIAG Frame".to_string(),
            artist: "MiraLite".to_string(),
            is_playing: true,
        },
        bambulab: BambuState {
            printer_name: cfg.bambulab.printer_name.clone(),
            connected: true,
            gcode_state: "RUNNING".to_string(),
            subtask_name: "Demo_X2D.3mf".to_string(),
            mc_percent: 42,
            remaining_minutes: 37,
            layer_num: 84,
            total_layer_num: 200,
            nozzle_temp: 220.0,
            nozzle_target: 220.0,
            nozzle_temp_2: Some(180.0),
            bed_temp: 55.0,
            bed_target: 55.0,
            chamber_temp: Some(36.0),
            ams_active_tray: Some("AMS #1".to_string()),
            last_error: None,
        },
        wow: WowState::default(),
    };
    let renderer = DashboardRenderer::new();
    let canvas = renderer.render_canvas(cfg, &snap, None, cfg.dashboard.active_view, None);
    let (jpeg, w, h) = renderer.encode_for_hardware(&canvas, cfg)?;
    let pkts = device::protocol::build_image_packets_no_commit(
        &jpeg,
        device::protocol::D69_SCREEN_TARGET_ID,
        w,
        h,
    );
    let head: Vec<String> = pkts[0][..48].iter().map(|b| format!("{b:02X}")).collect();
    println!(
        "7) Sending DRA frame: {} JPEG bytes ({}x{}), {} HID packets (no STP)",
        jpeg.len(),
        w,
        h,
        pkts.len()
    );
    println!("   pkt[0][0..48]: {}", head.join(" "));
    dev.send_jpeg_frame_raw(&jpeg, device::protocol::D69_SCREEN_TARGET_ID, w, h, false)?;
    log_reply("DRA(no STP)", dev.read_reply(300));
    println!("=== DIAG DONE ===");
    Ok(())
}

fn run_probe_modes(cfg: &AppConfig) -> Result<()> {
    let dev = D69Device::open(cfg.device.vid, cfg.device.pid)?;
    println!(
        "=== D69SE PROBE-MODES: {} ({:04X}:{:04X}) ser={} ===",
        dev.summary.product, dev.summary.vid, dev.summary.pid, dev.summary.serial
    );

    let mut sysmon = SysmonCollector::new();
    std::thread::sleep(Duration::from_millis(200));
    let snap = DashboardSnapshot {
        clock: ClockState::now(),
        sysmon: sysmon.sample(),
        weather: WeatherState {
            city: cfg.weather.city.clone(),
            temperature_c: Some(12.3),
            humidity_pct: Some(68),
            wind_kmh: Some(14.0),
            weather_code: Some(1),
            last_error: None,
        },
        media: MediaState {
            title: "PROBE MODES".to_string(),
            artist: "MiraLite".to_string(),
            is_playing: true,
        },
        bambulab: BambuState {
            printer_name: cfg.bambulab.printer_name.clone(),
            connected: true,
            gcode_state: "RUNNING".to_string(),
            subtask_name: "Demo_X2D.3mf".to_string(),
            mc_percent: 42,
            remaining_minutes: 37,
            layer_num: 84,
            total_layer_num: 200,
            nozzle_temp: 220.0,
            nozzle_target: 220.0,
            nozzle_temp_2: Some(180.0),
            bed_temp: 55.0,
            bed_target: 55.0,
            chamber_temp: Some(36.0),
            ams_active_tray: Some("AMS #1".to_string()),
            last_error: None,
        },
        wow: WowState::default(),
    };
    let renderer = DashboardRenderer::new();
    let canvas = renderer.render_canvas(cfg, &snap, None, cfg.dashboard.active_view, None);
    let (jpeg, w, h) = renderer.encode_for_hardware(&canvas, cfg)?;
    println!("Prepared 4:2:0 JPEG: {} bytes ({}x{})", jpeg.len(), w, h);

    // Test 1: Brightness 5% -> 2s -> 90%
    println!("\n[Test 1/5] Brightness 5% (hold 2s) -> 90% ...");
    dev.set_brightness(5)?;
    log_reply("T1 LIG(5)", dev.read_reply(150));
    std::thread::sleep(Duration::from_millis(2000));
    dev.set_brightness(90)?;
    log_reply("T1 LIG(90)", dev.read_reply(150));
    std::thread::sleep(Duration::from_millis(1000));

    // Test 2: SCREEN(0) + SET(0) + DRA(0xB1, 480x1280) + STP
    println!("\n[Test 2/5] SCREEN(0) + SET(0) + DRA(0xB1, 480x1280) + STP ...");
    dev.set_screen_mode(false)?;
    dev.set_status(0)?;
    dev.send_jpeg_frame_raw(&jpeg, device::protocol::D69_SCREEN_TARGET_ID, w, h, true)?;
    log_reply("T2 DRA(0xB1)+STP", dev.read_reply(200));
    std::thread::sleep(Duration::from_millis(2000));

    // Test 3: SCREEN(1) + M_V (1024-byte header, 0xB1, 480x1280)
    println!("\n[Test 3/5] SCREEN(1) + M_V (1024-byte header, 0xB1, 480x1280) ...");
    dev.set_screen_mode(true)?;
    let mv_pkts = device::protocol::build_mv_packets(
        &jpeg,
        device::protocol::D69_SCREEN_TARGET_ID,
        w,
        h,
    );
    dev.write_packets(&mv_pkts)?;
    log_reply("T3 M_V(0xB1)", dev.read_reply(200));
    std::thread::sleep(Duration::from_millis(2000));

    // Test 4: SCREEN(0) + DRA(0x01, 480x1280) + STP
    println!("\n[Test 4/5] SCREEN(0) + DRA(0x01, 480x1280) + STP ...");
    dev.set_screen_mode(false)?;
    dev.send_jpeg_frame_raw(&jpeg, 0x01, w, h, true)?;
    log_reply("T4 DRA(0x01)+STP", dev.read_reply(200));
    std::thread::sleep(Duration::from_millis(2000));

    // Test 5: SCREEN(0) + LOG(idx=0) + STP
    println!("\n[Test 5/5] SCREEN(0) + CRT\\0\\0LOG(idx=0) + STP ...");
    let log_pkts = device::protocol::build_log_packets(&jpeg, 0);
    dev.write_packets(&log_pkts)?;
    log_reply("T5 LOG(0)+STP", dev.read_reply(200));

    println!("\n=== PROBE-MODES DONE ===");
    Ok(())
}

fn run_render_preview(cfg: &AppConfig, out_dir: &str) -> Result<()> {
    std::fs::create_dir_all(out_dir)?;
    let mut demo_cfg = cfg.clone();
    demo_cfg.bambulab.enabled = true;
    demo_cfg.wow.enabled = true;
    demo_cfg.editor.pages = editor::default_pages(true);
    let mut sysmon = SysmonCollector::new();
    let snap = build_demo_snapshot(&demo_cfg, sysmon.sample());
    let renderer = DashboardRenderer::new();
    let empty_frames = std::collections::HashMap::new();

    for (idx, page) in demo_cfg.editor.pages.iter().enumerate() {
        let img = renderer.render_page(
            &demo_cfg,
            &snap,
            None,
            page,
            &empty_frames,
            Some((idx, demo_cfg.editor.pages.len())),
        );
        let file = std::path::Path::new(out_dir).join(format!("page_{}_{}.png", page.id, idx));
        img.save(&file)?;
        println!("Saved {}", file.display());
    }

    // Custom page demo with Image/GIF widget + Clock + Weather
    let mut custom = editor::new_custom_page(99, "Custom Demo".to_string());
    custom.landscape_widgets = vec![
        config::WidgetInstance::new(1, WidgetKind::Clock, 0, 0, 5, 2),
        config::WidgetInstance::new(2, WidgetKind::Weather, 0, 2, 5, 2),
        config::WidgetInstance::new(3, WidgetKind::Image, 5, 0, 7, 4),
    ];
    let img_c = renderer.render_page(&demo_cfg, &snap, None, &custom, &empty_frames, Some((0, 2)));
    let file_c = std::path::Path::new(out_dir).join("custom_with_image.png");
    img_c.save(&file_c)?;
    println!("Saved {}", file_c.display());
    Ok(())
}

fn run_render_theme_previews(cfg: &AppConfig, out_dir: &str) -> Result<()> {
    std::fs::create_dir_all(out_dir)?;
    let mut demo_cfg = cfg.clone();
    demo_cfg.bambulab.enabled = true;
    demo_cfg.wow.enabled = true;
    demo_cfg.editor.pages = editor::default_pages(true);
    let mut sysmon = SysmonCollector::new();
    let snap = build_demo_snapshot(&demo_cfg, sysmon.sample());
    let renderer = DashboardRenderer::new();
    let empty_frames = std::collections::HashMap::new();
    let overview = &demo_cfg.editor.pages[0];

    let reg = themes::default_offline_theme_registry();
    for entry in &reg.themes {
        let img = renderer.render_page_with_theme(
            &demo_cfg,
            &snap,
            None,
            overview,
            &empty_frames,
            Some((0, 4)),
            &entry.style,
            0.0,
        );
        let file = std::path::Path::new(out_dir).join(format!("{}.png", entry.id));
        img.save(&file)?;
        println!("Saved {}", file.display());
    }
    Ok(())
}

fn run_render_display_previews(cfg: &AppConfig, out_dir: &str) -> Result<()> {
    std::fs::create_dir_all(out_dir)?;
    let mut demo_cfg = cfg.clone();
    demo_cfg.bambulab.enabled = true;
    demo_cfg.wow.enabled = true;
    demo_cfg.editor.pages = editor::default_pages(true);
    let mut sysmon = SysmonCollector::new();
    let snap = build_demo_snapshot(&demo_cfg, sysmon.sample());
    let renderer = DashboardRenderer::new();
    let empty_frames = std::collections::HashMap::new();
    let overview = &demo_cfg.editor.pages[0];

    let targets = [
        ("d69_1280x480", DisplayModel::MiraboxD69, DisplayResolutionPreset::Bar1280x480),
        ("turing35_480x320", DisplayModel::Turing35, DisplayResolutionPreset::Hd1280x720),
        ("turing88_1920x480", DisplayModel::Turing88, DisplayResolutionPreset::Ultrawide1920x480),
        ("web_1280x720", DisplayModel::WebDisplay, DisplayResolutionPreset::Hd1280x720),
        ("hdmi_1920x1080", DisplayModel::MonitorWindow, DisplayResolutionPreset::Fhd1920x1080),
        ("hdmi_2560x1440", DisplayModel::MonitorWindow, DisplayResolutionPreset::Qhd2560x1440),
    ];

    for (name, model, preset) in targets {
        demo_cfg.device.model = model;
        demo_cfg.device.resolution_preset = preset;
        let img = renderer.render_page(&demo_cfg, &snap, None, overview, &empty_frames, Some((0, 4)));
        let file = std::path::Path::new(out_dir).join(format!("{name}.png"));
        img.save(&file)?;
        println!("Saved {} ({}x{})", file.display(), img.width(), img.height());
    }
    Ok(())
}

fn log_reply(label: &str, res: Result<Option<Vec<u8>>>) {
    match res {
        Ok(Some(bytes)) => {
            let show = bytes.len().min(32);
            let hex: Vec<String> = bytes[..show].iter().map(|b| format!("{b:02X}")).collect();
            let asc: String = bytes[..show]
                .iter()
                .map(|&b| if (32..=126).contains(&b) { b as char } else { '.' })
                .collect();
            println!("RX [{label}] ({} bytes): {} | {}", bytes.len(), hex.join(" "), asc);
        }
        Ok(None) => println!("RX [{label}]: <timeout / no reply>"),
        Err(e) => println!("RX [{label}] error: {e}"),
    }
}
