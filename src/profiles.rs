use crate::config::AppConfig;
use crate::secrets;
use anyhow::{bail, Context, Result};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// 16 distinct geometric vector icons for user profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProfileIcon {
    #[default]
    Monitor,
    Gamepad,
    Printer,
    Terminal,
    Music,
    Bolt,
    Star,
    Shield,
    Cube,
    Home,
    Briefcase,
    Flame,
    Sun,
    Moon,
    Heart,
    Compass,
}

impl ProfileIcon {
    pub const ALL: [ProfileIcon; 16] = [
        ProfileIcon::Monitor,
        ProfileIcon::Gamepad,
        ProfileIcon::Printer,
        ProfileIcon::Terminal,
        ProfileIcon::Music,
        ProfileIcon::Bolt,
        ProfileIcon::Star,
        ProfileIcon::Shield,
        ProfileIcon::Cube,
        ProfileIcon::Home,
        ProfileIcon::Briefcase,
        ProfileIcon::Flame,
        ProfileIcon::Sun,
        ProfileIcon::Moon,
        ProfileIcon::Heart,
        ProfileIcon::Compass,
    ];
}

pub const BG_SWATCHES: [[u8; 3]; 10] = [
    [16, 40, 34],  // Phosphor Mint dark
    [18, 35, 62],  // Deep Cobalt
    [52, 34, 16],  // Amber Dusk
    [56, 20, 28],  // Crimson Dark
    [38, 24, 58],  // Royal Violet
    [28, 34, 44],  // Machined Slate
    [14, 50, 38],  // Emerald Night
    [24, 28, 64],  // Indigo
    [54, 30, 20],  // Copper
    [20, 23, 28],  // Obsidian
];

pub const ICON_SWATCHES: [[u8; 3]; 10] = [
    [46, 230, 166], // Cold Phosphor Mint
    [242, 244, 247], // Pure White
    [242, 169, 59], // Signal Amber
    [56, 189, 248], // Sky Cyan
    [248, 113, 113], // Coral Red
    [192, 132, 252], // Neon Violet
    [163, 230, 53], // Acid Lime
    [250, 204, 21], // Bright Gold
    [251, 113, 133], // Electric Rose
    [148, 163, 184], // Brushed Silver
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProfileMeta {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon: ProfileIcon,
    #[serde(default = "default_bg_color")]
    pub bg_color: [u8; 3],
    #[serde(default = "default_icon_color")]
    pub icon_color: [u8; 3],
}

fn default_bg_color() -> [u8; 3] {
    BG_SWATCHES[0]
}

fn default_icon_color() -> [u8; 3] {
    ICON_SWATCHES[0]
}

impl ProfileMeta {
    pub fn default_profile() -> Self {
        Self {
            id: "default".to_string(),
            name: "Default".to_string(),
            icon: ProfileIcon::Monitor,
            bg_color: BG_SWATCHES[0],
            icon_color: ICON_SWATCHES[0],
        }
    }

    pub fn bg_color32(&self) -> egui::Color32 {
        egui::Color32::from_rgb(self.bg_color[0], self.bg_color[1], self.bg_color[2])
    }

    pub fn icon_color32(&self) -> egui::Color32 {
        egui::Color32::from_rgb(self.icon_color[0], self.icon_color[1], self.icon_color[2])
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileStore {
    pub active_id: String,
    pub profiles: Vec<ProfileMeta>,
    #[serde(skip)]
    base_dir: Option<PathBuf>,
}

pub fn validate_profile_id(id: &str) -> Result<()> {
    if id.is_empty() || id.len() > 48 {
        bail!("Invalid profile id length");
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        bail!("Invalid characters in profile id '{id}'");
    }
    Ok(())
}

impl ProfileStore {
    fn root_dir(&self) -> PathBuf {
        if let Some(ref d) = self.base_dir {
            d.clone()
        } else {
            AppConfig::config_dir()
        }
    }

    fn index_path(&self) -> PathBuf {
        self.root_dir().join("profiles.json")
    }

    pub fn profile_config_path(&self, id: &str) -> PathBuf {
        self.root_dir().join("profiles").join(format!("{id}.toml"))
    }

    pub fn active_profile(&self) -> &ProfileMeta {
        self.profiles
            .iter()
            .find(|p| p.id == self.active_id)
            .unwrap_or(&self.profiles[0])
    }

    pub fn load_or_init() -> (Self, AppConfig) {
        Self::load_or_init_in(AppConfig::config_dir())
    }

    pub fn load_or_init_in(base_dir: PathBuf) -> (Self, AppConfig) {
        let index_path = base_dir.join("profiles.json");
        if let Ok(raw) = fs::read_to_string(&index_path) {
            if let Ok(mut store) = serde_json::from_str::<ProfileStore>(&raw) {
                store.base_dir = Some(base_dir.clone());
                store.profiles.retain(|p| validate_profile_id(&p.id).is_ok());
                if store.profiles.is_empty() {
                    store.profiles.push(ProfileMeta::default_profile());
                }
                if !store.profiles.iter().any(|p| p.id == store.active_id) {
                    store.active_id = store.profiles[0].id.clone();
                }
                let cfg = store.load_config_for(&store.active_id);
                return (store, cfg);
            }
        }

        // First-run migration from legacy single config.toml
        let legacy_path = base_dir.join("config.toml");
        let cfg = AppConfig::load_from(&legacy_path);
        let default_meta = ProfileMeta::default_profile();
        let store = ProfileStore {
            active_id: default_meta.id.clone(),
            profiles: vec![default_meta],
            base_dir: Some(base_dir),
        };
        let _ = store.save_index();
        let _ = store.save_config_for(&store.active_id, &cfg);
        (store, cfg)
    }

    fn use_os_keychain(&self) -> bool {
        match &self.base_dir {
            None => true,
            Some(dir) => dir == &AppConfig::config_dir(),
        }
    }

    fn load_config_for(&self, id: &str) -> AppConfig {
        let path = self.profile_config_path(id);
        let mut cfg = AppConfig::load_from(&path);
        if self.use_os_keychain() {
            if let Some(secret) = secrets::load_bambu_access_code(id) {
                cfg.bambulab.access_code = secret;
            } else if !cfg.bambulab.access_code.trim().is_empty() {
                // One-time transparent migration from legacy plaintext TOML into OS keychain
                if secrets::store_bambu_access_code(id, &cfg.bambulab.access_code) {
                    let mut scrubbed = cfg.clone();
                    scrubbed.bambulab.access_code.clear();
                    let _ = scrubbed.save_to(&path);
                }
            }
        }
        cfg
    }

    pub fn save_index(&self) -> Result<()> {
        let path = self.index_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&path, json).with_context(|| format!("Failed to write {}", path.display()))?;
        Ok(())
    }

    pub fn save_active_config(&self, cfg: &AppConfig) -> Result<()> {
        self.save_config_for(&self.active_id, cfg)
    }

    pub fn save_config_for(&self, id: &str, cfg: &AppConfig) -> Result<()> {
        validate_profile_id(id)?;
        let path = self.profile_config_path(id);
        if self.use_os_keychain() && secrets::store_bambu_access_code(id, &cfg.bambulab.access_code)
        {
            let mut to_disk = cfg.clone();
            to_disk.bambulab.access_code.clear();
            return to_disk.save_to(&path);
        }
        cfg.save_to(&path)
    }

    pub fn active_config_path(&self) -> PathBuf {
        self.profile_config_path(&self.active_id)
    }

    fn next_unique_id(&self, name: &str) -> String {
        let slug: String = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let trimmed = slug.trim_matches('-');
        let base = if trimmed.is_empty() {
            "profile".to_string()
        } else {
            trimmed.chars().take(24).collect()
        };
        if !self.profiles.iter().any(|p| p.id == base) {
            return base;
        }
        for n in 2..10_000 {
            let candidate = format!("{base}-{n}");
            if !self.profiles.iter().any(|p| p.id == candidate) {
                return candidate;
            }
        }
        format!("profile-{}", self.profiles.len() + 1)
    }

    pub fn create_profile(
        &mut self,
        name: String,
        icon: ProfileIcon,
        bg_color: [u8; 3],
        icon_color: [u8; 3],
        seed_cfg: &AppConfig,
    ) -> Result<ProfileMeta> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            bail!("Profile name cannot be empty");
        }
        let id = self.next_unique_id(clean_name);
        let meta = ProfileMeta {
            id: id.clone(),
            name: clean_name.to_string(),
            icon,
            bg_color,
            icon_color,
        };
        self.save_config_for(&id, seed_cfg)?;
        self.profiles.push(meta.clone());
        self.save_index()?;
        Ok(meta)
    }

    pub fn update_profile(
        &mut self,
        id: &str,
        name: String,
        icon: ProfileIcon,
        bg_color: [u8; 3],
        icon_color: [u8; 3],
    ) -> Result<()> {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            bail!("Profile name cannot be empty");
        }
        let Some(p) = self.profiles.iter_mut().find(|p| p.id == id) else {
            bail!("Profile '{id}' not found");
        };
        p.name = clean_name.to_string();
        p.icon = icon;
        p.bg_color = bg_color;
        p.icon_color = icon_color;
        self.save_index()?;
        Ok(())
    }

    pub fn switch_to(&mut self, target_id: &str, current_cfg: &AppConfig) -> Result<AppConfig> {
        validate_profile_id(target_id)?;
        if !self.profiles.iter().any(|p| p.id == target_id) {
            bail!("Profile '{target_id}' not found");
        }
        if self.active_id == target_id {
            return Ok(current_cfg.clone());
        }
        // Persist current profile before switching
        let _ = self.save_active_config(current_cfg);
        self.active_id = target_id.to_string();
        self.save_index()?;
        Ok(self.load_config_for(target_id))
    }

    pub fn delete_profile(&mut self, id: &str) -> Result<Option<AppConfig>> {
        validate_profile_id(id)?;
        if self.profiles.len() <= 1 {
            bail!("Cannot delete the last remaining profile");
        }
        let Some(pos) = self.profiles.iter().position(|p| p.id == id) else {
            bail!("Profile '{id}' not found");
        };
        let path = self.profile_config_path(id);
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
        if self.use_os_keychain() {
            secrets::delete_bambu_access_code(id);
        }
        self.profiles.remove(pos);

        let switched_cfg = if self.active_id == id {
            self.active_id = self.profiles[0].id.clone();
            Some(self.load_config_for(&self.active_id))
        } else {
            None
        };
        self.save_index()?;
        Ok(switched_cfg)
    }

    #[allow(dead_code)]
    pub fn exists_on_disk(&self, id: &str) -> bool {
        Path::new(&self.profile_config_path(id)).is_file()
    }
}

/// Renders a crisp profile avatar tile with custom background color, hairline border, and vector icon.
pub fn draw_profile_avatar(
    painter: &egui::Painter,
    rect: egui::Rect,
    bg: egui::Color32,
    icon: ProfileIcon,
    fg: egui::Color32,
    border: egui::Color32,
) {
    let rounding = egui::Rounding::same((rect.width() * 0.16).clamp(3.0, 8.0));
    painter.rect(rect, rounding, bg, egui::Stroke::new(1.0_f32, border));
    draw_profile_icon(painter, rect.shrink(rect.width() * 0.2), icon, fg);
}

/// Draws one of 16 distinct geometric vector icons centered in `rect`.
pub fn draw_profile_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    icon: ProfileIcon,
    color: egui::Color32,
) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    let sw = (r * 0.19).clamp(1.2, 2.4);
    let s = egui::Stroke::new(sw, color);

    match icon {
        ProfileIcon::Monitor => {
            let scr = egui::Rect::from_center_size(
                c + egui::vec2(0.0, -r * 0.14),
                egui::vec2(r * 1.7, r * 1.15),
            );
            painter.rect_stroke(scr, 1.5, s);
            painter.line_segment(
                [c + egui::vec2(0.0, r * 0.44), c + egui::vec2(0.0, r * 0.82)],
                s,
            );
            painter.line_segment(
                [
                    c + egui::vec2(-r * 0.45, r * 0.82),
                    c + egui::vec2(r * 0.45, r * 0.82),
                ],
                s,
            );
        }
        ProfileIcon::Gamepad => {
            let body = egui::Rect::from_center_size(c, egui::vec2(r * 1.75, r * 1.1));
            painter.rect_stroke(body, r * 0.38, s);
            // D-pad left
            let dp = c + egui::vec2(-r * 0.42, 0.0);
            painter.line_segment([dp + egui::vec2(-r * 0.22, 0.0), dp + egui::vec2(r * 0.22, 0.0)], s);
            painter.line_segment([dp + egui::vec2(0.0, -r * 0.22), dp + egui::vec2(0.0, r * 0.22)], s);
            // Buttons right
            painter.circle_filled(c + egui::vec2(r * 0.34, -r * 0.16), sw * 0.85, color);
            painter.circle_filled(c + egui::vec2(r * 0.54, r * 0.12), sw * 0.85, color);
        }
        ProfileIcon::Printer => {
            let frame = egui::Rect::from_center_size(c, egui::vec2(r * 1.55, r * 1.55));
            painter.rect_stroke(frame, 1.5, s);
            painter.line_segment(
                [
                    c + egui::vec2(-r * 0.72, -r * 0.25),
                    c + egui::vec2(r * 0.72, -r * 0.25),
                ],
                s,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + egui::vec2(-r * 0.22, -r * 0.25),
                    c + egui::vec2(r * 0.22, -r * 0.25),
                    c + egui::vec2(0.0, r * 0.2),
                ],
                color,
                egui::Stroke::NONE,
            ));
            painter.line_segment(
                [
                    c + egui::vec2(-r * 0.48, r * 0.52),
                    c + egui::vec2(r * 0.48, r * 0.52),
                ],
                s,
            );
        }
        ProfileIcon::Terminal => {
            let box_r = egui::Rect::from_center_size(c, egui::vec2(r * 1.65, r * 1.35));
            painter.rect_stroke(box_r, 1.5, s);
            painter.line_segment(
                [
                    c + egui::vec2(-r * 0.48, -r * 0.28),
                    c + egui::vec2(-r * 0.16, 0.0),
                ],
                s,
            );
            painter.line_segment(
                [
                    c + egui::vec2(-r * 0.16, 0.0),
                    c + egui::vec2(-r * 0.48, r * 0.28),
                ],
                s,
            );
            painter.line_segment(
                [
                    c + egui::vec2(r * 0.02, r * 0.28),
                    c + egui::vec2(r * 0.5, r * 0.28),
                ],
                s,
            );
        }
        ProfileIcon::Music => {
            let bars = [
                (-0.56, 0.35),
                (-0.20, 0.85),
                (0.18, 0.55),
                (0.54, 0.75),
            ];
            for (x_off, h_frac) in bars {
                let x = c.x + r * x_off;
                let y_bot = c.y + r * 0.65;
                let y_top = y_bot - r * 1.3 * h_frac;
                painter.line_segment([egui::pos2(x, y_top), egui::pos2(x, y_bot)], egui::Stroke::new(sw * 1.25, color));
            }
        }
        ProfileIcon::Bolt => {
            let pts = vec![
                c + egui::vec2(r * 0.12, -r * 0.88),
                c + egui::vec2(-r * 0.55, r * 0.08),
                c + egui::vec2(r * 0.02, r * 0.08),
                c + egui::vec2(-r * 0.15, r * 0.88),
                c + egui::vec2(r * 0.55, -r * 0.1),
                c + egui::vec2(-r * 0.02, -r * 0.1),
            ];
            painter.add(egui::Shape::closed_line(pts, s));
        }
        ProfileIcon::Star => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
                let rad = if i % 2 == 0 { r * 0.9 } else { r * 0.4 };
                pts.push(c + egui::vec2(angle.cos() * rad, angle.sin() * rad));
            }
            painter.add(egui::Shape::closed_line(pts, s));
        }
        ProfileIcon::Shield => {
            let pts = vec![
                c + egui::vec2(0.0, -r * 0.88),
                c + egui::vec2(r * 0.74, -r * 0.54),
                c + egui::vec2(r * 0.64, r * 0.22),
                c + egui::vec2(0.0, r * 0.88),
                c + egui::vec2(-r * 0.64, r * 0.22),
                c + egui::vec2(-r * 0.74, -r * 0.54),
            ];
            painter.add(egui::Shape::closed_line(pts, s));
            painter.line_segment([c + egui::vec2(0.0, -r * 0.42), c + egui::vec2(0.0, r * 0.42)], s);
            painter.line_segment([c + egui::vec2(-r * 0.34, -r * 0.08), c + egui::vec2(r * 0.34, -r * 0.08)], s);
        }
        ProfileIcon::Cube => {
            let mut hex = Vec::with_capacity(6);
            for i in 0..6 {
                let a = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::FRAC_PI_3;
                hex.push(c + egui::vec2(a.cos() * r * 0.86, a.sin() * r * 0.86));
            }
            painter.add(egui::Shape::closed_line(hex.clone(), s));
            painter.line_segment([c, hex[1]], s);
            painter.line_segment([c, hex[3]], s);
            painter.line_segment([c, hex[5]], s);
        }
        ProfileIcon::Home => {
            painter.line_segment([c + egui::vec2(-r * 0.82, -r * 0.04), c + egui::vec2(0.0, -r * 0.82)], s);
            painter.line_segment([c + egui::vec2(0.0, -r * 0.82), c + egui::vec2(r * 0.82, -r * 0.04)], s);
            let wall = egui::Rect::from_min_max(
                c + egui::vec2(-r * 0.58, -r * 0.04),
                c + egui::vec2(r * 0.58, r * 0.76),
            );
            painter.rect_stroke(wall, 0.5, s);
            painter.line_segment([c + egui::vec2(0.0, r * 0.28), c + egui::vec2(0.0, r * 0.76)], s);
        }
        ProfileIcon::Briefcase => {
            let bag = egui::Rect::from_center_size(
                c + egui::vec2(0.0, r * 0.14),
                egui::vec2(r * 1.65, r * 1.15),
            );
            painter.rect_stroke(bag, 2.0, s);
            let handle = egui::Rect::from_min_max(
                c + egui::vec2(-r * 0.34, -r * 0.76),
                c + egui::vec2(r * 0.34, -r * 0.42),
            );
            painter.rect_stroke(handle, 1.0, s);
            painter.line_segment(
                [c + egui::vec2(-r * 0.8, r * 0.04), c + egui::vec2(r * 0.8, r * 0.04)],
                s,
            );
        }
        ProfileIcon::Flame => {
            let outer = vec![
                c + egui::vec2(0.0, -r * 0.9),
                c + egui::vec2(r * 0.62, -r * 0.12),
                c + egui::vec2(r * 0.52, r * 0.58),
                c + egui::vec2(0.0, r * 0.88),
                c + egui::vec2(-r * 0.52, r * 0.58),
                c + egui::vec2(-r * 0.62, -r * 0.12),
            ];
            painter.add(egui::Shape::closed_line(outer, s));
            painter.circle_filled(c + egui::vec2(0.0, r * 0.34), r * 0.22, color);
        }
        ProfileIcon::Sun => {
            painter.circle_stroke(c, r * 0.4, s);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let dir = egui::vec2(a.cos(), a.sin());
                painter.line_segment([c + dir * (r * 0.62), c + dir * (r * 0.9)], s);
            }
        }
        ProfileIcon::Moon => {
            let pts = vec![
                c + egui::vec2(r * 0.28, -r * 0.8),
                c + egui::vec2(-r * 0.34, -r * 0.58),
                c + egui::vec2(-r * 0.72, 0.0),
                c + egui::vec2(-r * 0.38, r * 0.66),
                c + egui::vec2(r * 0.34, r * 0.78),
                c + egui::vec2(r * 0.68, r * 0.36),
                c + egui::vec2(r * 0.06, r * 0.36),
                c + egui::vec2(-r * 0.14, -r * 0.04),
                c + egui::vec2(r * 0.08, -r * 0.48),
            ];
            painter.add(egui::Shape::closed_line(pts, s));
        }
        ProfileIcon::Heart => {
            let pts = vec![
                c + egui::vec2(0.0, r * 0.84),
                c + egui::vec2(-r * 0.78, -r * 0.04),
                c + egui::vec2(-r * 0.72, -r * 0.56),
                c + egui::vec2(-r * 0.28, -r * 0.74),
                c + egui::vec2(0.0, -r * 0.34),
                c + egui::vec2(r * 0.28, -r * 0.74),
                c + egui::vec2(r * 0.72, -r * 0.56),
                c + egui::vec2(r * 0.78, -r * 0.04),
            ];
            painter.add(egui::Shape::closed_line(pts, s));
        }
        ProfileIcon::Compass => {
            painter.circle_stroke(c, r * 0.84, s);
            let needle = vec![
                c + egui::vec2(r * 0.36, -r * 0.36),
                c + egui::vec2(r * 0.1, r * 0.1),
                c + egui::vec2(-r * 0.36, r * 0.36),
                c + egui::vec2(-r * 0.1, -r * 0.1),
            ];
            painter.add(egui::Shape::closed_line(needle, s));
            painter.circle_filled(c, sw * 0.65, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn all_16_icons_roundtrip_serde() {
        assert_eq!(ProfileIcon::ALL.len(), 16);
        let mut names = std::collections::HashSet::new();
        for icon in ProfileIcon::ALL {
            let json = serde_json::to_string(&icon).expect("serialize");
            assert!(names.insert(json.clone()), "duplicate icon {json}");
            let back: ProfileIcon = serde_json::from_str(&json).expect("deserialize");
            assert_eq!(back, icon);
        }
    }

    #[test]
    fn profile_create_switch_update_delete_lifecycle() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!("miralite_profiles_test_{nanos}"));
        let _ = fs::remove_dir_all(&tmp);

        let (mut store, mut cfg1) = ProfileStore::load_or_init_in(tmp.clone());
        assert_eq!(store.profiles.len(), 1);
        assert_eq!(store.active_id, "default");

        cfg1.device.brightness = 42;
        store.save_active_config(&cfg1).expect("save default");

        let mut cfg2_seed = AppConfig::default();
        cfg2_seed.device.brightness = 95;
        let created = store
            .create_profile(
                "Gaming".to_string(),
                ProfileIcon::Gamepad,
                BG_SWATCHES[2],
                ICON_SWATCHES[2],
                &cfg2_seed,
            )
            .expect("create gaming");
        assert_eq!(store.profiles.len(), 2);

        let loaded2 = store.switch_to(&created.id, &cfg1).expect("switch gaming");
        assert_eq!(loaded2.device.brightness, 95);
        assert_eq!(store.active_id, created.id);

        store
            .update_profile(
                &created.id,
                "Raid Night".to_string(),
                ProfileIcon::Shield,
                BG_SWATCHES[3],
                ICON_SWATCHES[4],
            )
            .expect("update profile");
        assert_eq!(store.active_profile().name, "Raid Night");
        assert_eq!(store.active_profile().icon, ProfileIcon::Shield);

        let switched_back = store
            .delete_profile(&created.id)
            .expect("delete gaming")
            .expect("switched back to default");
        assert_eq!(switched_back.device.brightness, 42);
        assert_eq!(store.profiles.len(), 1);
        assert!(store.delete_profile("default").is_err());
        assert!(validate_profile_id("../escape").is_err());
        assert!(validate_profile_id("bad/id").is_err());
        assert!(validate_profile_id("gaming-2").is_ok());

        let _ = fs::remove_dir_all(&tmp);
    }
}
