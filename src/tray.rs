//! Cross-platform system tray (Windows notification area / macOS menu bar)
//! so closing the main window minimizes `MiraLite` to the background tray
//! while keeping the D69SE display alive.

use crate::i18n::{self, Language};
use anyhow::{Context, Result};
use eframe::egui;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const WINDOW_TITLE: &str = "MiraLite";

pub struct TrayHandle {
    _tray: TrayIcon,
    show_item: MenuItem,
    next_item: MenuItem,
    quit_item: MenuItem,
}

impl TrayHandle {
    pub fn set_language(&self, lang: Language) {
        self.show_item.set_text(i18n::t(lang, "tray.show"));
        self.next_item.set_text(i18n::t(lang, "tray.next_dashboard"));
        self.quit_item.set_text(i18n::t(lang, "tray.quit"));
    }
}

/// Generates a crisp 32×32 RGBA icon representing the D69 display with a live status dot.
pub fn generate_icon_rgba() -> (Vec<u8>, u32, u32) {
    const W: u32 = 32;
    const H: u32 = 32;
    let mut rgba = vec![0u8; (W * H * 4) as usize];

    let set_px = |buf: &mut [u8], x: u32, y: u32, c: [u8; 4]| {
        let idx = ((y * W + x) * 4) as usize;
        buf[idx..idx + 4].copy_from_slice(&c);
    };

    let bg = [15, 23, 42, 255];      // #0F172A dark slate
    let bezel = [56, 189, 248, 255]; // #38BDF8 cyan-blue bezel
    let screen = [30, 41, 59, 255];  // #1E293B inner screen
    let bar = [96, 165, 250, 255];   // #60A5FA mini dashboard bar
    let dot = [52, 211, 153, 255];   // #34D399 green status dot

    for y in 0..H {
        for x in 0..W {
            // Rounded outer square (radius ~5)
            let dx = if x < 5 { 5 - x } else if x >= W - 5 { x - (W - 6) } else { 0 };
            let dy = if y < 5 { 5 - y } else if y >= H - 5 { y - (H - 6) } else { 0 };
            if dx * dx + dy * dy <= 25 {
                set_px(&mut rgba, x, y, bg);
            }
        }
    }

    // Wide D69 display bezel: x in 4..28, y in 9..23
    for y in 9..23 {
        for x in 4..28 {
            set_px(&mut rgba, x, y, bezel);
        }
    }
    // Inner screen: x in 6..26, y in 11..21
    for y in 11..21 {
        for x in 6..26 {
            set_px(&mut rgba, x, y, screen);
        }
    }
    // Stylized dashboard bars inside screen
    for y in 13..15 {
        for x in 8..17 {
            set_px(&mut rgba, x, y, bar);
        }
    }
    for y in 17..19 {
        for x in 8..21 {
            set_px(&mut rgba, x, y, bar);
        }
    }
    // Live green status dot (top-right inside screen)
    for y in 12..16 {
        for x in 20..24 {
            set_px(&mut rgba, x, y, dot);
        }
    }

    (rgba, W, H)
}

#[cfg(target_os = "windows")]
fn find_app_hwnd() -> *mut core::ffi::c_void {
    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> *mut core::ffi::c_void;
    }
    let wide: Vec<u16> = WINDOW_TITLE.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { FindWindowW(core::ptr::null(), wide.as_ptr()) }
}

#[cfg(target_os = "windows")]
fn show_window_native() {
    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(hwnd: *mut core::ffi::c_void, n_cmd_show: i32) -> i32;
        fn IsIconic(hwnd: *mut core::ffi::c_void) -> i32;
        fn SetForegroundWindow(hwnd: *mut core::ffi::c_void) -> i32;
    }
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    let hwnd = find_app_hwnd();
    if !hwnd.is_null() {
        unsafe {
            let cmd = if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW };
            ShowWindow(hwnd, cmd);
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(target_os = "windows")]
fn close_window_native() {
    #[link(name = "user32")]
    extern "system" {
        fn PostMessageW(hwnd: *mut core::ffi::c_void, msg: u32, wparam: usize, lparam: isize) -> i32;
    }
    const WM_CLOSE: u32 = 0x0010;
    let hwnd = find_app_hwnd();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn show_window_native() {}

#[cfg(not(target_os = "windows"))]
fn close_window_native() {}

fn show_window(ctx: &egui::Context) {
    show_window_native();
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

pub fn init_tray(
    ctx: egui::Context,
    allow_exit: Arc<AtomicBool>,
    carousel_skip: Arc<AtomicU64>,
    lang: Language,
) -> Result<TrayHandle> {
    let menu = Menu::new();
    let show_item = MenuItem::new(i18n::t(lang, "tray.show"), true, None);
    let next_item = MenuItem::new(i18n::t(lang, "tray.next_dashboard"), true, None);
    let quit_item = MenuItem::new(i18n::t(lang, "tray.quit"), true, None);

    let show_id = show_item.id().clone();
    let next_id = next_item.id().clone();
    let quit_id = quit_item.id().clone();

    menu.append(&show_item)?;
    menu.append(&next_item)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&quit_item)?;

    let (rgba, w, h) = generate_icon_rgba();
    let icon = Icon::from_rgba(rgba, w, h).context("Failed to create tray icon from RGBA")?;

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip(WINDOW_TITLE)
        .with_icon(icon)
        .build()
        .context("Failed to build system tray icon")?;

    std::thread::spawn(move || loop {
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id == show_id {
                show_window(&ctx);
            } else if ev.id == next_id {
                carousel_skip.fetch_add(1, Ordering::Relaxed);
            } else if ev.id == quit_id {
                allow_exit.store(true, Ordering::SeqCst);
                close_window_native();
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                ctx.request_repaint();
                return;
            }
        }

        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            match ev {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    show_window(&ctx);
                }
                _ => {}
            }
        }

        std::thread::sleep(Duration::from_millis(50));
    });

    Ok(TrayHandle {
        _tray: tray,
        show_item,
        next_item,
        quit_item,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_32x32_icon() {
        let (rgba, w, h) = generate_icon_rgba();
        assert_eq!(w, 32);
        assert_eq!(h, 32);
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        let opaque_pixels = rgba.chunks_exact(4).filter(|p| p[3] > 0).count();
        assert!(opaque_pixels > 500, "icon should have visible body");
    }
}
