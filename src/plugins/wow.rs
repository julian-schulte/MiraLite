//! World of Warcraft (Forever / Classic / Retail) telemetry plugin.
//!
//! Supports two 100% ToS-safe data sources from the `MiraD69Bridge` addon:
//! 1. `SavedVariables` Lua file (`MiraD69Bridge.lua`) updated on `/reload` & logout.
//! 2. Gamma- & UI-scale-proof 36-block live pixel strip at top-left `(0, 0)`:
//!    - Block 0: Sync Green    `RGB(0, 255, 0)`
//!    - Block 1: Sync Magenta  `RGB(255, 0, 255)`
//!    - Blocks 2..33: 32 data blocks × 3 bits (1 bit per channel, threshold 128) = 96 bits
//!      (80-bit payload + CRC-16-CCITT)
//!    - Block 34: End-Sync Cyan   `RGB(0, 255, 255)`
//!    - Block 35: End-Sync Yellow `RGB(255, 255, 0)`

use crate::i18n::{self, Language};
use std::fs;
use std::path::Path;
use std::time::SystemTime;

const DATA_BLOCKS: usize = 32;
const TOTAL_BITS: usize = DATA_BLOCKS * 3; // 96

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WowDataSource {
    #[default]
    None,
    SavedVariables,
    LivePixel,
}

impl WowDataSource {
    pub fn badge_label(self, lang: Language) -> String {
        let key = match self {
            WowDataSource::None => "wow_source.none",
            WowDataSource::SavedVariables => "wow_source.saved",
            WowDataSource::LivePixel => "wow_source.live",
        };
        i18n::t(lang, key)
    }
}

#[derive(Debug, Clone)]
pub struct WowState {
    pub source: WowDataSource,
    pub char_name: String,
    pub realm: String,
    pub class_name: String,
    pub level: u16,
    pub zone: String,
    pub sub_zone: String,
    pub money_copper: u64,
    pub session_start_copper: Option<u64>,
    pub bag_free: u16,
    pub bag_total: u16,
    pub durability_pct: u8,
    pub item_level: u16,
    pub has_mail: bool,
    pub in_combat: bool,
}

impl Default for WowState {
    fn default() -> Self {
        Self {
            source: WowDataSource::None,
            char_name: String::new(),
            realm: String::new(),
            class_name: String::new(),
            level: 0,
            zone: String::new(),
            sub_zone: String::new(),
            money_copper: 0,
            session_start_copper: None,
            bag_free: 0,
            bag_total: 0,
            durability_pct: 100,
            item_level: 0,
            has_mail: false,
            in_combat: false,
        }
    }
}

impl WowState {
    pub fn session_delta_copper(&self) -> i64 {
        match self.session_start_copper {
            Some(start) => (self.money_copper as i128 - start as i128) as i64,
            None => 0,
        }
    }

    pub fn bag_used_frac(&self) -> f32 {
        if self.bag_total == 0 {
            return 0.0;
        }
        let used = self.bag_total.saturating_sub(self.bag_free);
        (used as f32 / self.bag_total as f32).clamp(0.0, 1.0)
    }

    pub fn apply_saved_variables(&mut self, content: &str) -> bool {
        let Some(parsed) = parse_saved_variables(content) else {
            return false;
        };
        self.char_name = parsed.char_name;
        self.realm = parsed.realm;
        self.class_name = parsed.class_name;
        self.level = parsed.level;
        self.zone = parsed.zone;
        self.sub_zone = parsed.sub_zone;
        self.money_copper = parsed.money_copper;
        if parsed.session_start_copper.is_some() {
            self.session_start_copper = parsed.session_start_copper;
        } else if self.session_start_copper.is_none() {
            self.session_start_copper = Some(parsed.money_copper);
        }
        self.bag_free = parsed.bag_free;
        self.bag_total = parsed.bag_total;
        self.durability_pct = parsed.durability_pct;
        self.item_level = parsed.item_level;
        self.has_mail = parsed.has_mail;
        self.in_combat = parsed.in_combat;
        if self.source == WowDataSource::None {
            self.source = WowDataSource::SavedVariables;
        }
        true
    }

    pub fn apply_pixel_payload(&mut self, decoded: PixelPayload) {
        self.money_copper = decoded.money_copper;
        if self.session_start_copper.is_none() {
            self.session_start_copper = Some(decoded.money_copper);
        }
        self.bag_free = decoded.bag_free;
        self.bag_total = decoded.bag_total;
        self.durability_pct = decoded.durability_pct;
        self.level = decoded.level;
        self.item_level = decoded.item_level;
        self.has_mail = decoded.has_mail;
        self.in_combat = decoded.in_combat;
        self.source = WowDataSource::LivePixel;
    }
}

pub struct WowCollector {
    pub state: WowState,
    last_mtime: Option<SystemTime>,
    last_path: String,
}

impl Default for WowCollector {
    fn default() -> Self {
        Self {
            state: WowState::default(),
            last_mtime: None,
            last_path: String::new(),
        }
    }
}

impl WowCollector {
    pub fn poll(&mut self, saved_vars_path: &str, pixel_bridge_enabled: bool) -> WowState {
        // 1. SavedVariables file (checks mtime so unchanged files aren't re-parsed)
        let path_trimmed = saved_vars_path.trim();
        if !path_trimmed.is_empty() {
            if self.last_path != path_trimmed {
                self.last_path = path_trimmed.to_string();
                self.last_mtime = None;
            }
            let p = Path::new(path_trimmed);
            if let Ok(meta) = fs::metadata(p) {
                let mtime = meta.modified().ok();
                if mtime != self.last_mtime {
                    if let Ok(content) = fs::read_to_string(p) {
                        if self.state.apply_saved_variables(&content) {
                            self.last_mtime = mtime;
                        }
                    }
                }
            }
        }

        // 2. Live gamma- & scale-proof pixel bridge
        if pixel_bridge_enabled {
            if let Some(payload) = read_pixel_strip_from_screen() {
                self.state.apply_pixel_payload(payload);
            } else if self.state.source == WowDataSource::LivePixel {
                self.state.source = if !self.state.char_name.is_empty() {
                    WowDataSource::SavedVariables
                } else {
                    WowDataSource::None
                };
            }
        }

        self.state.clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PixelPayload {
    pub money_copper: u64,
    pub bag_free: u16,
    pub bag_total: u16,
    pub durability_pct: u8,
    pub level: u16,
    pub item_level: u16,
    pub has_mail: bool,
    pub in_combat: bool,
}

fn read_bits(bits: &[bool; TOTAL_BITS], start: usize, len: usize) -> u64 {
    let mut val = 0u64;
    for i in 0..len {
        if bits[start + i] {
            val |= 1u64 << i;
        }
    }
    val
}

fn crc16_ccitt(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in bytes {
        for bit_idx in (0..8).rev() {
            let data_bit = ((b >> bit_idx) & 1) as u16;
            let msb = (crc >> 15) & 1;
            crc = crc.wrapping_shl(1);
            if msb != data_bit {
                crc ^= 0x1021;
            }
        }
    }
    crc
}

pub fn decode_bitstream(bits: &[bool; TOTAL_BITS]) -> Option<PixelPayload> {
    // Reserved bits 78..79 must be 0
    if bits[78] || bits[79] {
        return None;
    }

    // Pack bits 0..80 into 10 bytes (LSB-first per byte) and verify CRC-16-CCITT
    let mut buf = [0u8; 10];
    for byte_i in 0..10 {
        for bit_i in 0..8 {
            if bits[byte_i * 8 + bit_i] {
                buf[byte_i] |= 1u8 << bit_i;
            }
        }
    }
    let expected_crc = crc16_ccitt(&buf);
    let actual_crc = read_bits(bits, 80, 16) as u16;
    if actual_crc != expected_crc {
        return None;
    }

    let money_copper = read_bits(bits, 0, 36);
    let bag_free = read_bits(bits, 36, 8) as u16;
    let bag_total = read_bits(bits, 44, 8) as u16;
    let durability_raw = read_bits(bits, 52, 7);
    if bag_free > bag_total || durability_raw > 100 {
        return None;
    }
    let durability_pct = durability_raw as u8;
    let level = read_bits(bits, 59, 7) as u16;
    let item_level = read_bits(bits, 66, 10) as u16;
    let has_mail = bits[76];
    let in_combat = bits[77];

    Some(PixelPayload {
        money_copper,
        bag_free,
        bag_total,
        durability_pct,
        level,
        item_level,
        has_mail,
        in_combat,
    })
}

fn try_decode_at_width(pixels: &[(u8, u8, u8)], bw: f32) -> Option<PixelPayload> {
    if bw < 0.8 {
        return None;
    }
    let mut bits = [false; TOTAL_BITS];
    for b in 0..DATA_BLOCKS {
        let cx = ((2.5 + b as f32) * bw).floor() as usize;
        if cx >= pixels.len() {
            return None;
        }
        let (r, g, bl) = pixels[cx];
        bits[b * 3] = r >= 128;
        bits[b * 3 + 1] = g >= 128;
        bits[b * 3 + 2] = bl >= 128;
    }
    decode_bitstream(&bits)
}

/// Auto-detect block width from the pure-Green (block 0) + pure-Magenta (block 1)
/// sync header, calibrate exact fractional width from the trailing Cyan (block 34)
/// -> Yellow (block 35) transition, and verify with CRC-16-CCITT (no blind sweep).
pub fn decode_scanline(pixels: &[(u8, u8, u8)]) -> Option<PixelPayload> {
    let is_green = |c: (u8, u8, u8)| c.0 < 128 && c.1 >= 128 && c.2 < 128;
    let is_magenta = |c: (u8, u8, u8)| c.0 >= 128 && c.1 < 128 && c.2 >= 128;
    let is_cyan = |c: (u8, u8, u8)| c.0 < 128 && c.1 >= 128 && c.2 >= 128;
    let is_yellow = |c: (u8, u8, u8)| c.0 >= 128 && c.1 >= 128 && c.2 < 128;

    let mut block_w = 0usize;
    while block_w < pixels.len() && is_green(pixels[block_w]) {
        block_w += 1;
    }
    if !(1..=16).contains(&block_w) {
        return None;
    }

    let mag_center = block_w + block_w / 2;
    if mag_center >= pixels.len() || !is_magenta(pixels[mag_center]) {
        return None;
    }

    let search_start = (((block_w.saturating_sub(1)) as f32) * 34.0).floor().max(1.0) as usize;
    let search_end = pixels.len().min(((block_w as f32 + 1.0) * 37.0).ceil() as usize);
    if search_start >= search_end {
        return None;
    }

    // Scan backwards for the Cyan -> Yellow edge at block boundary 34 -> 35
    for x_edge in (search_start..search_end).rev() {
        if is_cyan(pixels[x_edge - 1]) && is_yellow(pixels[x_edge]) {
            let bw_exact = x_edge as f32 / 35.0;
            let cyan_cx = (34.5 * bw_exact).floor() as usize;
            let yellow_cx = (35.5 * bw_exact).floor() as usize;
            if cyan_cx >= pixels.len() || yellow_cx >= pixels.len() {
                continue;
            }
            if !is_cyan(pixels[cyan_cx]) || !is_yellow(pixels[yellow_cx]) {
                continue;
            }
            for bw in [bw_exact, bw_exact - 0.015, bw_exact + 0.015] {
                if let Some(payload) = try_decode_at_width(pixels, bw) {
                    return Some(payload);
                }
            }
        }
    }

    None
}

pub fn format_gold(copper: u64) -> String {
    let gold = copper / 10_000;
    let silver = (copper / 100) % 100;
    let cop = copper % 100;
    if gold >= 1_000 {
        format!("{}g {}s", format_thousands(gold), silver)
    } else if gold > 0 {
        format!("{gold}g {silver:02}s")
    } else if silver > 0 {
        format!("{silver}s {cop:02}c")
    } else {
        format!("{cop}c")
    }
}

pub fn format_gold_delta(delta: i64) -> String {
    if delta == 0 {
        return "±0g".to_string();
    }
    let sign = if delta > 0 { "+" } else { "-" };
    format!("{sign}{}", format_gold(delta.unsigned_abs()))
}

fn format_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn parse_saved_variables(content: &str) -> Option<WowState> {
    if !content.contains("MiraD69DB") {
        return None;
    }
    let mut st = WowState::default();
    st.char_name = extract_lua_string(content, "charName").unwrap_or_default();
    st.realm = extract_lua_string(content, "realm").unwrap_or_default();
    st.class_name = extract_lua_string(content, "className").unwrap_or_default();
    st.level = extract_lua_u64(content, "level").unwrap_or(0) as u16;
    st.zone = extract_lua_string(content, "zone").unwrap_or_default();
    st.sub_zone = extract_lua_string(content, "subZone").unwrap_or_default();
    st.money_copper = extract_lua_u64(content, "moneyCopper").unwrap_or(0);
    st.session_start_copper = extract_lua_u64(content, "sessionStartCopper");
    st.bag_free = extract_lua_u64(content, "bagFree").unwrap_or(0) as u16;
    st.bag_total = extract_lua_u64(content, "bagTotal").unwrap_or(0) as u16;
    st.durability_pct = extract_lua_u64(content, "durabilityPct").unwrap_or(100).min(100) as u8;
    st.item_level = extract_lua_u64(content, "itemLevel").unwrap_or(0) as u16;
    st.has_mail = extract_lua_bool(content, "hasMail").unwrap_or(false);
    st.in_combat = extract_lua_bool(content, "inCombat").unwrap_or(false);
    st.source = WowDataSource::SavedVariables;
    Some(st)
}

fn find_lua_value<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("[\"{key}\"]");
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(&needle) {
            let after_eq = rest.trim_start().strip_prefix('=')?;
            return Some(after_eq.trim().trim_end_matches(','));
        }
    }
    None
}

fn extract_lua_string(content: &str, key: &str) -> Option<String> {
    let val = find_lua_value(content, key)?;
    let inner = val.strip_prefix('"')?.strip_suffix('"')?;
    Some(inner.replace("\\\"", "\"").replace("\\\\", "\\"))
}

fn extract_lua_u64(content: &str, key: &str) -> Option<u64> {
    let val = find_lua_value(content, key)?;
    val.trim().parse::<u64>().ok()
}

fn extract_lua_bool(content: &str, key: &str) -> Option<bool> {
    match find_lua_value(content, key)?.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
fn read_pixel_strip_from_screen() -> Option<PixelPayload> {
    use core::ffi::c_void;

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetDC(hwnd: *mut c_void) -> *mut c_void;
        fn ReleaseDC(hwnd: *mut c_void, hdc: *mut c_void) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
        fn CreateCompatibleBitmap(hdc: *mut c_void, w: i32, h: i32) -> *mut c_void;
        fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
        fn DeleteObject(h: *mut c_void) -> i32;
        fn DeleteDC(hdc: *mut c_void) -> i32;
        fn BitBlt(
            hdc_dst: *mut c_void,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            hdc_src: *mut c_void,
            sx: i32,
            sy: i32,
            rop: u32,
        ) -> i32;
        fn GetDIBits(
            hdc: *mut c_void,
            hbmp: *mut c_void,
            start: u32,
            lines: u32,
            bits: *mut c_void,
            bmi: *mut BitmapInfoHeader,
            usage: u32,
        ) -> i32;
    }

    const WIDTH: i32 = 640;
    const SRCCOPY: u32 = 0x00CC_0020;

    let mut bgra = [0u8; (WIDTH as usize) * 4];
    unsafe {
        let screen_dc = GetDC(core::ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        let bmp = CreateCompatibleBitmap(screen_dc, WIDTH, 1);
        if mem_dc.is_null() || bmp.is_null() {
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            if !mem_dc.is_null() {
                DeleteDC(mem_dc);
            }
            ReleaseDC(core::ptr::null_mut(), screen_dc);
            return None;
        }

        let old = SelectObject(mem_dc, bmp);
        let ok = BitBlt(mem_dc, 0, 0, WIDTH, 1, screen_dc, 0, 1, SRCCOPY) != 0;
        let mut got = 0;
        if ok {
            let mut bi = BitmapInfoHeader {
                bi_size: core::mem::size_of::<BitmapInfoHeader>() as u32,
                bi_width: WIDTH,
                bi_height: -1,
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: 0,
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            };
            got = GetDIBits(
                mem_dc,
                bmp,
                0,
                1,
                bgra.as_mut_ptr() as *mut c_void,
                &mut bi,
                0,
            );
        }

        SelectObject(mem_dc, old);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
        ReleaseDC(core::ptr::null_mut(), screen_dc);

        if got == 0 {
            return None;
        }
    }

    let mut pixels = Vec::with_capacity(WIDTH as usize);
    for chunk in bgra.chunks_exact(4) {
        // DIB is BGRA
        pixels.push((chunk[2], chunk[1], chunk[0]));
    }
    decode_scanline(&pixels)
}

#[cfg(not(target_os = "windows"))]
fn read_pixel_strip_from_screen() -> Option<PixelPayload> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_payload_bits(p: &PixelPayload) -> [bool; TOTAL_BITS] {
        let mut bits = [false; TOTAL_BITS];
        let write = |bits: &mut [bool; TOTAL_BITS], start: usize, val: u64, len: usize| {
            for i in 0..len {
                bits[start + i] = ((val >> i) & 1) != 0;
            }
        };
        write(&mut bits, 0, p.money_copper, 36);
        write(&mut bits, 36, p.bag_free as u64, 8);
        write(&mut bits, 44, p.bag_total as u64, 8);
        write(&mut bits, 52, p.durability_pct as u64, 7);
        write(&mut bits, 59, p.level as u64, 7);
        write(&mut bits, 66, p.item_level as u64, 10);
        bits[76] = p.has_mail;
        bits[77] = p.in_combat;
        bits[78] = false;
        bits[79] = false;

        let mut buf = [0u8; 10];
        for byte_i in 0..10 {
            for bit_i in 0..8 {
                if bits[byte_i * 8 + bit_i] {
                    buf[byte_i] |= 1u8 << bit_i;
                }
            }
        }
        let crc = crc16_ccitt(&buf);
        write(&mut bits, 80, crc as u64, 16);
        bits
    }

    fn encode_test_scanline(p: &PixelPayload, block_w: usize, gamma_jitter: i16) -> Vec<(u8, u8, u8)> {
        let bits = encode_payload_bits(p);

        let hi = (255 + gamma_jitter).clamp(160, 255) as u8;
        let lo = (0 + gamma_jitter.abs()).clamp(0, 60) as u8;
        let bit_c = |b: bool| if b { hi } else { lo };

        let mut line = Vec::new();
        for _ in 0..block_w {
            line.push((lo, hi, lo)); // Sync Green
        }
        for _ in 0..block_w {
            line.push((hi, lo, hi)); // Sync Magenta
        }
        for b in 0..DATA_BLOCKS {
            let col = (bit_c(bits[b * 3]), bit_c(bits[b * 3 + 1]), bit_c(bits[b * 3 + 2]));
            for _ in 0..block_w {
                line.push(col);
            }
        }
        for _ in 0..block_w {
            line.push((lo, hi, hi)); // End-Sync Cyan
        }
        for _ in 0..block_w {
            line.push((hi, hi, lo)); // End-Sync Yellow
        }
        line
    }

    #[test]
    fn decodes_scanline_across_scales_and_gamma_shift() {
        let expected = PixelPayload {
            money_copper: 123_456_789,
            bag_free: 14,
            bag_total: 76,
            durability_pct: 92,
            level: 60,
            item_level: 72,
            has_mail: true,
            in_combat: false,
        };
        for bw in [1, 2, 4, 6] {
            let line = encode_test_scanline(&expected, bw, -28);
            let got = decode_scanline(&line).expect("scanline decoded");
            assert_eq!(got, expected);
        }
    }

    fn encode_fractional_test_scanline(p: &PixelPayload, block_w: f32) -> Vec<(u8, u8, u8)> {
        let bits = encode_payload_bits(p);
        let bit_c = |b: bool| if b { 254u8 } else { 0u8 };
        let mut colors: Vec<(u8, u8, u8)> = vec![(0, 254, 0), (254, 0, 254)];
        for b in 0..DATA_BLOCKS {
            colors.push((
                bit_c(bits[b * 3]),
                bit_c(bits[b * 3 + 1]),
                bit_c(bits[b * 3 + 2]),
            ));
        }
        colors.push((0, 254, 254)); // End-Sync Cyan (34)
        colors.push((254, 254, 0)); // End-Sync Yellow (35)

        let mut line = Vec::new();
        for (i, col) in colors.into_iter().enumerate() {
            let x0 = (i as f32 * block_w).round() as usize;
            let x1 = ((i + 1) as f32 * block_w).round() as usize;
            for _ in x0..x1 {
                line.push(col);
            }
        }
        line
    }

    #[test]
    fn decodes_fractional_ui_scale_scanline() {
        let expected = PixelPayload {
            money_copper: 144,
            bag_free: 14,
            bag_total: 16,
            durability_pct: 98,
            level: 8,
            item_level: 11,
            has_mail: false,
            in_combat: false,
        };
        for bw in [3.7333_f32, 3.75_f32, 2.3333_f32] {
            let line = encode_fractional_test_scanline(&expected, bw);
            assert_eq!(decode_scanline(&line).expect("fractional decode"), expected);
        }
    }

    #[test]
    fn rejects_corrupted_or_unaligned_scanline() {
        let payload = PixelPayload {
            money_copper: 144,
            bag_free: 14,
            bag_total: 16,
            durability_pct: 98,
            level: 8,
            item_level: 11,
            has_mail: false,
            in_combat: false,
        };
        // Flipping any single bit must fail CRC-16
        let orig = encode_payload_bits(&payload);
        for i in 0..TOTAL_BITS {
            let mut corrupted = orig;
            corrupted[i] = !corrupted[i];
            assert!(decode_bitstream(&corrupted).is_none(), "bit {i} flip should fail");
        }
        // Old 30-block scanline without Cyan->Yellow end-sync must be rejected
        let mut old_strip = Vec::new();
        for _ in 0..4 {
            old_strip.push((0, 254, 0));
        }
        for _ in 0..4 {
            old_strip.push((254, 0, 254));
        }
        for _ in 0..112 {
            old_strip.push((0, 0, 0));
        }
        assert!(decode_scanline(&old_strip).is_none());
    }

    #[test]
    fn parses_saved_variables_lua() {
        let lua = r#"
MiraD69DB = {
    ["charName"] = "Thrallor",
    ["realm"] = "Forever EU",
    ["className"] = "WARRIOR",
    ["level"] = 60,
    ["zone"] = "Stranglethorn Vale",
    ["subZone"] = "Booty Bay",
    ["moneyCopper"] = 12345678,
    ["sessionStartCopper"] = 12000000,
    ["bagFree"] = 18,
    ["bagTotal"] = 76,
    ["durabilityPct"] = 87,
    ["itemLevel"] = 68,
    ["hasMail"] = true,
    ["inCombat"] = false,
}
"#;
        let st = parse_saved_variables(lua).expect("parsed");
        assert_eq!(st.char_name, "Thrallor");
        assert_eq!(st.level, 60);
        assert_eq!(st.zone, "Stranglethorn Vale");
        assert_eq!(st.money_copper, 12_345_678);
        assert_eq!(st.bag_free, 18);
        assert_eq!(st.bag_total, 76);
        assert_eq!(st.durability_pct, 87);
        assert_eq!(st.item_level, 68);
        assert!(st.has_mail);
        assert!(!st.in_combat);
    }

    #[test]
    fn formats_gold_and_delta() {
        assert_eq!(format_gold(12_345_678), "1.234g 56s");
        assert_eq!(format_gold(425_300), "42g 53s");
        assert_eq!(format_gold(530), "5s 30c");
        assert_eq!(format_gold_delta(150_000), "+15g 00s");
        assert_eq!(format_gold_delta(-25_000), "-2g 50s");
        assert_eq!(format_gold_delta(0), "±0g");
    }
}
