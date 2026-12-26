//! Cross-platform OS autostart management (Windows Registry / macOS LaunchAgent).
//!
//! Never spawns shell processes on Windows — writes directly to
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\MiraLite`.

use anyhow::{Context, Result};
use std::path::Path;

#[cfg(any(target_os = "windows", test))]
pub fn build_windows_run_command(exe_path: &Path, start_minimized: bool) -> String {
    let exe = exe_path.display().to_string();
    if start_minimized {
        format!("\"{exe}\" --minimized")
    } else {
        format!("\"{exe}\"")
    }
}

/// Synchronizes the OS autostart entry with the user's settings.
pub fn sync_autostart(enabled: bool, start_minimized: bool) -> Result<()> {
    let exe = std::env::current_exe().context("Could not determine current executable path")?;
    sync_autostart_for_exe(&exe, enabled, start_minimized)
}

#[cfg(target_os = "windows")]
fn sync_autostart_for_exe(exe_path: &Path, enabled: bool, start_minimized: bool) -> Result<()> {
    use core::ffi::c_void;

    type Hkey = *mut c_void;
    const HKEY_CURRENT_USER: Hkey = 0x8000_0001usize as Hkey;
    const KEY_SET_VALUE: u32 = 0x0002;
    const REG_SZ: u32 = 1;
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_FILE_NOT_FOUND: u32 = 2;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            hkey: Hkey,
            sub_key: *const u16,
            reserved: u32,
            class: *const u16,
            options: u32,
            sam_desired: u32,
            security_attributes: *const c_void,
            phk_result: *mut Hkey,
            disposition: *mut u32,
        ) -> u32;
        fn RegSetValueExW(
            hkey: Hkey,
            value_name: *const u16,
            reserved: u32,
            dw_type: u32,
            data: *const u8,
            cb_data: u32,
        ) -> u32;
        fn RegDeleteValueW(hkey: Hkey, value_name: *const u16) -> u32;
        fn RegCloseKey(hkey: Hkey) -> u32;
    }

    let subkey: Vec<u16> = r"Software\Microsoft\Windows\CurrentVersion\Run"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let value_name: Vec<u16> = "MiraLite"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut hkey: Hkey = core::ptr::null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            core::ptr::null(),
            0,
            KEY_SET_VALUE,
            core::ptr::null(),
            &mut hkey,
            core::ptr::null_mut(),
        )
    };
    if status != ERROR_SUCCESS {
        anyhow::bail!("Failed to open Run registry key (code {status})");
    }

    let result = if enabled {
        let cmd = build_windows_run_command(exe_path, start_minimized);
        let wide_val: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = (wide_val.len() * 2) as u32;
        let rc = unsafe {
            RegSetValueExW(
                hkey,
                value_name.as_ptr(),
                0,
                REG_SZ,
                wide_val.as_ptr() as *const u8,
                byte_len,
            )
        };
        if rc != ERROR_SUCCESS {
            Err(anyhow::anyhow!("Failed to set autostart value (code {rc})"))
        } else {
            Ok(())
        }
    } else {
        let rc = unsafe { RegDeleteValueW(hkey, value_name.as_ptr()) };
        if rc != ERROR_SUCCESS && rc != ERROR_FILE_NOT_FOUND {
            Err(anyhow::anyhow!("Failed to remove autostart value (code {rc})"))
        } else {
            Ok(())
        }
    };

    unsafe {
        RegCloseKey(hkey);
    }
    result
}

#[cfg(target_os = "macos")]
fn sync_autostart_for_exe(exe_path: &Path, enabled: bool, start_minimized: bool) -> Result<()> {
    let home = std::env::var("HOME").context("HOME environment variable not set")?;
    let agents_dir = Path::new(&home).join("Library/LaunchAgents");
    let plist_path = agents_dir.join("de.miralite.app.plist");

    if !enabled {
        if plist_path.exists() {
            std::fs::remove_file(&plist_path)
                .with_context(|| format!("Failed to remove {}", plist_path.display()))?;
        }
        return Ok(());
    }

    std::fs::create_dir_all(&agents_dir)
        .with_context(|| format!("Failed to create {}", agents_dir.display()))?;
    let exe_escaped = xml_escape(&exe_path.display().to_string());
    let extra_arg = if start_minimized {
        "\n        <string>--minimized</string>"
    } else {
        ""
    };
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>de.miralite.app</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe_escaped}</string>{extra_arg}
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    );
    std::fs::write(&plist_path, plist)
        .with_context(|| format!("Failed to write {}", plist_path.display()))?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn sync_autostart_for_exe(_exe_path: &Path, _enabled: bool, _start_minimized: bool) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_windows_autostart_command_with_and_without_minimized() {
        let p = Path::new(r"C:\Program Files\MiraLite\miralite.exe");
        assert_eq!(
            build_windows_run_command(p, false),
            r#""C:\Program Files\MiraLite\miralite.exe""#
        );
        assert_eq!(
            build_windows_run_command(p, true),
            r#""C:\Program Files\MiraLite\miralite.exe" --minimized"#
        );
    }
}
