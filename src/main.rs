mod config;
mod device;
mod plugins;
mod renderer;
mod tray;
mod ui;

use anyhow::Result;
use config::{AppConfig, DashboardView};
use device::{ConnectionStatus, D69Device};
use image::RgbaImage;
use plugins::background::BackgroundSource;
use plugins::bambulab::{run_bambu_loop, BambuState};
use plugins::clock::ClockState;
use plugins::media::{poll_media, MediaState};
use plugins::sysmon::SysmonCollector;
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

    let config = AppConfig::load();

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

    if args.iter().any(|a| a == "--probe-modes") {
        return run_probe_modes(&config);
    }

    let headless = args.iter().any(|a| a == "--headless");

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
    let preview: Arc<Mutex<Option<RgbaImage>>> = Arc::new(Mutex::new(None));
    let status: Arc<Mutex<ConnectionStatus>> = Arc::new(Mutex::new(ConnectionStatus::default()));
    let active_view_live: Arc<Mutex<DashboardView>> = Arc::new(Mutex::new(config.dashboard.active_view));
    let carousel_skip = Arc::new(AtomicU64::new(0));

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    // Weather background task
    {
        let mut cfg_r = config_rx.clone();
        rt.spawn(async move {
            loop {
                let cfg = cfg_r.borrow().clone();
                if cfg.widgets.weather {
                    if let Ok(w) = fetch_weather(&cfg.weather.city, cfg.weather.latitude, cfg.weather.longitude).await {
                        let _ = weather_tx.send(w);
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

    // Dedicated render + HID output thread
    let preview_w = Arc::clone(&preview);
    let status_w = Arc::clone(&status);
    let active_view_w = Arc::clone(&active_view_live);
    let skip_w = Arc::clone(&carousel_skip);
    let cfg_r = config_rx.clone();
    std::thread::spawn(move || {
        render_and_send_loop(
            cfg_r,
            weather_rx,
            media_rx,
            bambu_rx,
            wow_rx,
            preview_w,
            status_w,
            active_view_w,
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

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 760.0])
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
            let tray_handle = match tray::init_tray(
                cc.egui_ctx.clone(),
                Arc::clone(&allow_exit_ui),
                Arc::clone(&carousel_skip_ui),
            ) {
                Ok(h) => Some(h),
                Err(e) => {
                    tracing::warn!("System tray unavailable: {e}");
                    None
                }
            };
            Ok(Box::new(ui::MiraApp::new(
                config,
                config_tx,
                preview,
                status,
                bambu_rx_for_ui(&bambu_tx),
                wow_tx.subscribe(),
                active_view_live,
                carousel_skip,
                allow_exit_ui,
                tray_handle,
            )))
        }),
    )
    .map_err(|e| anyhow::anyhow!("GUI error: {e}"))?;

    Ok(())
}

fn bambu_rx_for_ui(tx: &watch::Sender<BambuState>) -> watch::Receiver<BambuState> {
    tx.subscribe()
}

fn render_and_send_loop(
    cfg_rx: watch::Receiver<AppConfig>,
    weather_rx: watch::Receiver<WeatherState>,
    media_rx: watch::Receiver<MediaState>,
    bambu_rx: watch::Receiver<BambuState>,
    wow_rx: watch::Receiver<WowState>,
    preview: Arc<Mutex<Option<RgbaImage>>>,
    status: Arc<Mutex<ConnectionStatus>>,
    active_view_live: Arc<Mutex<DashboardView>>,
    carousel_skip: Arc<AtomicU64>,
) {
    let renderer = DashboardRenderer::new();
    let mut sysmon = SysmonCollector::new();
    let mut bg = BackgroundSource::default();
    let mut dev: Option<D69Device> = None;
    let mut last_reconnect = Instant::now() - Duration::from_secs(10);
    let mut last_brightness: Option<u8> = None;
    let mut last_screen_on: Option<bool> = None;
    let mut frames_sent: u64 = 0;
    let mut carousel_index: usize = 0;
    let mut last_carousel_switch = Instant::now();
    let mut last_skip_seen = carousel_skip.load(Ordering::Relaxed);

    loop {
        let cfg = cfg_rx.borrow().clone();
        let (cw, ch) = cfg.device.orientation.canvas_size();
        bg.ensure_loaded(cfg.background.image_path.as_deref(), cw, ch);

        let (view_to_render, indicator) = if cfg.dashboard.carousel_enabled && !cfg.dashboard.carousel_views.is_empty() {
            let views = &cfg.dashboard.carousel_views;
            if carousel_index >= views.len() {
                carousel_index = 0;
            }
            let skip_now = carousel_skip.load(Ordering::Relaxed);
            if skip_now != last_skip_seen {
                last_skip_seen = skip_now;
                carousel_index = (carousel_index + 1) % views.len();
                last_carousel_switch = Instant::now();
            } else if views.len() > 1
                && last_carousel_switch.elapsed()
                    >= Duration::from_secs(cfg.dashboard.carousel_interval_secs.max(3))
            {
                carousel_index = (carousel_index + 1) % views.len();
                last_carousel_switch = Instant::now();
            }
            (views[carousel_index], Some((carousel_index, views.len())))
        } else {
            last_carousel_switch = Instant::now();
            (cfg.dashboard.active_view, None)
        };

        if let Ok(mut v) = active_view_live.lock() {
            *v = view_to_render;
        }

        let snap = DashboardSnapshot {
            clock: ClockState::now(),
            sysmon: sysmon.sample(),
            weather: weather_rx.borrow().clone(),
            media: media_rx.borrow().clone(),
            bambulab: bambu_rx.borrow().clone(),
            wow: wow_rx.borrow().clone(),
        };

        let canvas = renderer.render_canvas(&cfg, &snap, bg.current_frame(), view_to_render, indicator);
        if let Ok(mut guard) = preview.lock() {
            *guard = Some(canvas.clone());
        }

        // Connect / reconnect D69
        if dev.is_none() && last_reconnect.elapsed() >= Duration::from_secs(3) {
            last_reconnect = Instant::now();
            match D69Device::open(cfg.device.vid, cfg.device.pid) {
                Ok(d) => {
                    tracing::info!(
                        "Connected D69: {} ({:04X}:{:04X}) ser={}",
                        d.summary.product,
                        d.summary.vid,
                        d.summary.pid,
                        d.summary.serial
                    );
                    last_brightness = None;
                    last_screen_on = None;
                    dev = Some(d);
                }
                Err(e) => {
                    if let Ok(mut st) = status.lock() {
                        st.connected = false;
                        st.last_error = Some(e.to_string());
                    }
                }
            }
        }

        if let Some(d) = dev.as_mut() {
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

            if failed.is_none() && cfg.device.screen_on {
                match renderer.encode_for_hardware(&canvas, &cfg) {
                    Ok((jpeg, w, h)) => {
                        if let Err(e) = d.send_jpeg_frame(&jpeg, w, h) {
                            failed = Some(e.to_string());
                        } else {
                            frames_sent += 1;
                        }
                    }
                    Err(e) => {
                        failed = Some(e.to_string());
                    }
                }
            }

            if let Ok(mut st) = status.lock() {
                st.vid = d.summary.vid;
                st.pid = d.summary.pid;
                st.product = d.summary.product.clone();
                st.serial = d.summary.serial.clone();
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
                dev = None;
            }
        }

        let interval_ms = 1000 / u64::from(cfg.device.fps.clamp(1, 10));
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
            condition: "Heiter".to_string(),
            last_error: None,
        },
        media: MediaState {
            title: "Test-Frame erfolgreich".to_string(),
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
            condition: "Heiter".to_string(),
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
            condition: "Heiter".to_string(),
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
