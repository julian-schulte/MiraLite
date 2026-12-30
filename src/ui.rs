use crate::autostart;
use crate::config::{AppConfig, ImageFit, Orientation, WidgetInstance, WidgetKind};
use crate::device::display::{DisplayModel, DisplayResolutionPreset};
use crate::device::turing::{list_serial_ports, SerialPortSummary};
use crate::device::web::WebServerStatus;
use crate::device::ConnectionStatus;
use crate::editor::{self, ResizeEdge};
use crate::i18n::{self, Language};
use crate::plugins::bambulab::BambuState;
use crate::plugins::registry::{
    open_folder_in_os, plugin_install_dir, PluginEntry, PluginLibraryStore,
};
use crate::plugins::weather::WeatherState;
use crate::plugins::wow::{format_gold, WowState};
use crate::profiles::{
    draw_profile_avatar, ProfileIcon, ProfileMeta, ProfileStore, BG_SWATCHES, ICON_SWATCHES,
};
use crate::themes::{BarStyle, FrameStyle, ThemeEntry, ThemeLibraryStore, ThemeStyle};
use eframe::egui;
use image::RgbaImage;
use std::collections::HashMap;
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
    Library,
    Themes,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeFilter {
    All,
    Dark,
    Light,
    Installed,
}

impl ThemeFilter {
    const ALL: [ThemeFilter; 4] = [
        ThemeFilter::All,
        ThemeFilter::Dark,
        ThemeFilter::Light,
        ThemeFilter::Installed,
    ];

    fn label_key(self) -> &'static str {
        match self {
            ThemeFilter::All => "themes.filter_all",
            ThemeFilter::Dark => "themes.filter_dark",
            ThemeFilter::Light => "themes.filter_light",
            ThemeFilter::Installed => "themes.filter_installed",
        }
    }

    fn matches(self, entry: &ThemeEntry, installed: bool) -> bool {
        match self {
            ThemeFilter::All => true,
            ThemeFilter::Dark => !entry.style.is_light(),
            ThemeFilter::Light => entry.style.is_light(),
            ThemeFilter::Installed => installed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibraryFilter {
    All,
    Installed,
    Hardware,
    Gaming,
    Core,
    Media,
}

impl LibraryFilter {
    const ALL: [LibraryFilter; 6] = [
        LibraryFilter::All,
        LibraryFilter::Installed,
        LibraryFilter::Hardware,
        LibraryFilter::Gaming,
        LibraryFilter::Core,
        LibraryFilter::Media,
    ];

    fn label_key(self) -> &'static str {
        match self {
            LibraryFilter::All => "library.filter_all",
            LibraryFilter::Installed => "library.filter_installed",
            LibraryFilter::Hardware => "library.filter_hardware",
            LibraryFilter::Gaming => "library.filter_gaming",
            LibraryFilter::Core => "library.filter_core",
            LibraryFilter::Media => "library.filter_media",
        }
    }

    fn matches(self, entry: &PluginEntry, installed: bool) -> bool {
        match self {
            LibraryFilter::All => true,
            LibraryFilter::Installed => installed,
            LibraryFilter::Hardware => entry.category.eq_ignore_ascii_case("hardware"),
            LibraryFilter::Gaming => entry.category.eq_ignore_ascii_case("gaming"),
            LibraryFilter::Core => entry.category.eq_ignore_ascii_case("core"),
            LibraryFilter::Media => entry.category.eq_ignore_ascii_case("media"),
        }
    }
}

#[derive(Clone, Copy)]
enum NavIcon {
    Display,
    Library,
    Themes,
    Settings,
}

#[derive(Debug, Clone)]
struct ProfileEditorDraft {
    editing_id: Option<String>,
    name: String,
    icon: ProfileIcon,
    bg_color: [u8; 3],
    icon_color: [u8; 3],
    clone_current: bool,
    error: Option<String>,
}

#[derive(Debug, Clone)]
enum EditorDrag {
    FromLibrary {
        kind: WidgetKind,
    },
    Move {
        id: u64,
        orig_rect: (u8, u8, u8, u8),
        grab_col_off: i32,
        grab_row_off: i32,
        snapshot_before: Vec<WidgetInstance>,
        moved: bool,
    },
    Resize {
        id: u64,
        edge: ResizeEdge,
        orig_rect: (u8, u8, u8, u8),
        snapshot_before: Vec<WidgetInstance>,
        resized: bool,
    },
}

pub fn configure_theme(ctx: &egui::Context) {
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
    style.spacing.slider_width = 160.0;
    style.spacing.interact_size = egui::vec2(38.0, 26.0);
    ctx.set_style(style);
}

pub struct MiraApp {
    active_tab: NavTab,
    profile_store: ProfileStore,
    profile_switcher_open: bool,
    profile_editor: Option<ProfileEditorDraft>,
    config: AppConfig,
    config_tx: watch::Sender<AppConfig>,
    preview: Arc<Mutex<Option<(u64, Arc<RgbaImage>)>>>,
    last_preview_gen: u64,
    preview_tex: Option<egui::TextureHandle>,
    status: Arc<Mutex<ConnectionStatus>>,
    weather: watch::Receiver<WeatherState>,
    bambu: watch::Receiver<BambuState>,
    wow: watch::Receiver<WowState>,
    active_page_live: Arc<Mutex<u64>>,
    carousel_skip: Arc<AtomicU64>,
    allow_exit: Arc<AtomicBool>,
    tray: Option<crate::tray::TrayHandle>,
    dirty_since: Option<Instant>,
    last_save_ok: Option<Result<(), String>>,
    autostart_notice: Option<(String, bool)>,
    was_minimized: bool,
    // Live Preview Grid Editor state
    selected_widget_id: Option<u64>,
    drag_state: Option<EditorDrag>,
    undo_stack: Vec<Vec<WidgetInstance>>,
    last_preview_rect: Option<egui::Rect>,
    editor_notice: Option<(String, Instant)>,
    // Widget Library state
    library_store: PluginLibraryStore,
    library_textures: HashMap<String, egui::TextureHandle>,
    library_search: String,
    library_filter: LibraryFilter,
    selected_library_plugin: Option<String>,
    selected_screenshot_idx: usize,
    // Themes tab state
    theme_store: ThemeLibraryStore,
    theme_textures: HashMap<String, egui::TextureHandle>,
    theme_filter: ThemeFilter,
    // Multi-display state
    web_status: Arc<Mutex<WebServerStatus>>,
    serial_ports: Vec<SerialPortSummary>,
    serial_ports_scanned: bool,
    web_copy_notice: Option<Instant>,
}

impl MiraApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        profile_store: ProfileStore,
        config: AppConfig,
        config_tx: watch::Sender<AppConfig>,
        preview: Arc<Mutex<Option<(u64, Arc<RgbaImage>)>>>,
        status: Arc<Mutex<ConnectionStatus>>,
        web_status: Arc<Mutex<WebServerStatus>>,
        weather: watch::Receiver<WeatherState>,
        bambu: watch::Receiver<BambuState>,
        wow: watch::Receiver<WowState>,
        active_page_live: Arc<Mutex<u64>>,
        carousel_skip: Arc<AtomicU64>,
        allow_exit: Arc<AtomicBool>,
        tray: Option<crate::tray::TrayHandle>,
        rt_handle: tokio::runtime::Handle,
    ) -> Self {
        Self {
            active_tab: NavTab::Display,
            profile_store,
            profile_switcher_open: false,
            profile_editor: None,
            config,
            config_tx,
            preview,
            last_preview_gen: 0,
            preview_tex: None,
            status,
            weather,
            bambu,
            wow,
            active_page_live,
            carousel_skip,
            allow_exit,
            tray,
            dirty_since: None,
            last_save_ok: None,
            autostart_notice: None,
            was_minimized: false,
            selected_widget_id: None,
            drag_state: None,
            undo_stack: Vec::new(),
            last_preview_rect: None,
            editor_notice: None,
            library_store: PluginLibraryStore::new(rt_handle.clone()),
            library_textures: HashMap::new(),
            library_search: String::new(),
            library_filter: LibraryFilter::All,
            selected_library_plugin: None,
            selected_screenshot_idx: 0,
            theme_store: ThemeLibraryStore::new(rt_handle),
            theme_textures: HashMap::new(),
            theme_filter: ThemeFilter::All,
            web_status,
            serial_ports: Vec::new(),
            serial_ports_scanned: false,
            web_copy_notice: None,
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
        match self.profile_store.save_active_config(&self.config) {
            Ok(()) => self.last_save_ok = Some(Ok(())),
            Err(e) => self.last_save_ok = Some(Err(e.to_string())),
        }
    }

    fn switch_profile(&mut self, target_id: &str) {
        match self.profile_store.switch_to(target_id, &self.config) {
            Ok(mut loaded) => {
                loaded.sanitize();
                self.config = loaded;
                self.dirty_since = None;
                self.last_save_ok = Some(Ok(()));
                self.selected_widget_id = None;
                self.drag_state = None;
                self.undo_stack.clear();
                if let Some(t) = &self.tray {
                    t.set_language(self.config.general.language);
                }
                let _ = self.config_tx.send(self.config.clone());
            }
            Err(e) => {
                self.last_save_ok = Some(Err(e.to_string()));
            }
        }
    }

    fn uninstall_library_widget(&mut self, entry: &PluginEntry) {
        let lang = self.lang();
        let name = entry.display_name(lang).to_string();
        if let Err(err) = self.library_store.uninstall_plugin(&entry.id) {
            self.library_store.status_notice = Some((err.to_string(), false));
            return;
        }
        self.config
            .mark_plugin_uninstalled(&entry.id, entry.widget_kind());
        self.push_config(true);
        self.library_store.status_notice = Some((
            i18n::t_args(lang, "library.uninstalled_notice", &[("name", &name)]),
            true,
        ));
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

    fn push_undo_snapshot(&mut self, snapshot: Vec<WidgetInstance>) {
        if self.undo_stack.len() >= 25 {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(snapshot);
    }

    fn undo_layout(&mut self) {
        let ori = self.config.device.orientation;
        if let Some(prev) = self.undo_stack.pop() {
            *self.config.editor.active_page_mut().widgets_for_mut(ori) = prev;
            if let Some(sel) = self.selected_widget_id {
                if !self
                    .config
                    .editor
                    .active_page()
                    .widgets_for(ori)
                    .iter()
                    .any(|w| w.id == sel)
                {
                    self.selected_widget_id = None;
                }
            }
            self.push_config(true);
        }
    }

    fn add_widget_at(&mut self, kind: WidgetKind, pref_x: i32, pref_y: i32) {
        let ori = self.config.device.orientation;
        let (dw, dh) = kind.default_size(ori);
        let current = self
            .config
            .editor
            .active_page()
            .widgets_for(ori)
            .to_vec();
        if let Some((x, y, w, h)) =
            editor::find_best_slot(&current, ori, None, kind, pref_x, pref_y, dw, dh)
        {
            self.push_undo_snapshot(current);
            let widgets = self.config.editor.active_page_mut().widgets_for_mut(ori);
            let new_id = editor::next_widget_id(widgets);
            widgets.push(WidgetInstance::new(new_id, kind, x, y, w, h));
            self.selected_widget_id = Some(new_id);
            self.config.dashboard.carousel_enabled = false;
            self.editor_notice = None;
            self.push_config(true);
        } else {
            let msg = i18n::t(self.lang(), "editor.no_space");
            self.editor_notice = Some((msg, Instant::now()));
        }
    }

    fn remove_widget(&mut self, id: u64) {
        let ori = self.config.device.orientation;
        let snapshot = self
            .config
            .editor
            .active_page()
            .widgets_for(ori)
            .to_vec();
        let widgets = self.config.editor.active_page_mut().widgets_for_mut(ori);
        let before = widgets.len();
        widgets.retain(|w| w.id != id);
        if widgets.len() != before {
            self.push_undo_snapshot(snapshot);
            if self.selected_widget_id == Some(id) {
                self.selected_widget_id = None;
            }
            self.push_config(true);
        }
    }

    fn reset_active_page(&mut self) {
        let ori = self.config.device.orientation;
        let include_bambu = self.config.bambulab.enabled;
        let page_id = self.config.editor.active_page_id;
        let builtin = self.config.editor.active_page().builtin;
        let snapshot = self
            .config
            .editor
            .active_page()
            .widgets_for(ori)
            .to_vec();
        self.push_undo_snapshot(snapshot);

        if let Some(b) = builtin {
            let fresh = editor::prebuilt_page(page_id, b, include_bambu);
            *self.config.editor.active_page_mut().widgets_for_mut(ori) =
                fresh.widgets_for(ori).to_vec();
        } else {
            self.config.editor.active_page_mut().widgets_for_mut(ori).clear();
        }
        self.selected_widget_id = None;
        self.push_config(true);
    }

    fn create_custom_page(&mut self) {
        let lang = self.lang();
        let custom_num = self
            .config
            .editor
            .pages
            .iter()
            .filter(|p| p.builtin.is_none())
            .count()
            + 1;
        let n_str = custom_num.to_string();
        let name = i18n::t_args(lang, "pages.default_custom_name", &[("n", &n_str)]);
        let new_id = self.config.editor.next_page_id();
        self.config
            .editor
            .pages
            .push(editor::new_custom_page(new_id, name));
        self.config.editor.active_page_id = new_id;
        self.config.dashboard.carousel_enabled = false;
        self.selected_widget_id = None;
        self.undo_stack.clear();
        self.push_config(true);
    }

    fn delete_custom_page(&mut self, id: u64) {
        let is_custom = self
            .config
            .editor
            .page_by_id(id)
            .map_or(false, |p| p.builtin.is_none());
        if !is_custom {
            return;
        }
        self.config.editor.pages.retain(|p| p.id != id);
        if self.config.editor.active_page_id == id {
            self.config.editor.active_page_id = self.config.editor.pages[0].id;
        }
        self.selected_widget_id = None;
        self.undo_stack.clear();
        self.push_config(true);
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

        if let Some((_, ts)) = &self.editor_notice {
            if ts.elapsed() >= Duration::from_secs(4) {
                self.editor_notice = None;
            }
        }

        // Poll async Widget Library events (catalog fetch, image downloads, plugin installs)
        let newly_installed = self.library_store.poll_events();
        if !newly_installed.is_empty() {
            let lang_now = self.lang();
            for (plugin_id, widget_kind) in newly_installed {
                self.config.mark_plugin_installed(&plugin_id, widget_kind);
                let display_name = self
                    .library_store
                    .registry
                    .as_ref()
                    .and_then(|r| r.plugins.iter().find(|p| p.id == plugin_id))
                    .map(|p| p.display_name(lang_now).to_string())
                    .unwrap_or(plugin_id);
                self.library_store.status_notice = Some((
                    i18n::t_args(lang_now, "library.installed_notice", &[("name", &display_name)]),
                    true,
                ));
            }
            self.push_config(true);
        }

        // Lazily upload newly decoded remote plugin icons & gallery screenshots to GPU textures
        if !self.library_store.loaded_images.is_empty() {
            let pending_urls: Vec<String> = self
                .library_store
                .loaded_images
                .keys()
                .filter(|u| !self.library_textures.contains_key(*u))
                .cloned()
                .collect();
            for url in pending_urls {
                if let Some(img) = self.library_store.loaded_images.remove(&url) {
                    let size = [img.width() as usize, img.height() as usize];
                    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                    let tex = ctx.load_texture(
                        format!("lib_img_{url}"),
                        color_img,
                        egui::TextureOptions::LINEAR,
                    );
                    self.library_textures.insert(url, tex);
                }
            }
        }

        // Poll async Themes catalog / download events
        let newly_installed_themes = self.theme_store.poll_events();
        if !newly_installed_themes.is_empty() {
            let lang_now = self.lang();
            for (theme_id, style) in newly_installed_themes {
                self.config.active_theme_id = theme_id.clone();
                self.config.theme_style = Some(style);
                let display_name = self
                    .theme_store
                    .registry
                    .as_ref()
                    .and_then(|r| r.themes.iter().find(|t| t.id == theme_id))
                    .map(|t| t.display_name(lang_now).to_string())
                    .unwrap_or(theme_id);
                self.theme_store.status_notice = Some((
                    i18n::t_args(lang_now, "themes.applied_notice", &[("name", &display_name)]),
                    true,
                ));
            }
            self.push_config(true);
        }

        // Lazily upload decoded remote theme preview PNGs to GPU textures
        if !self.theme_store.loaded_previews.is_empty() {
            let pending_urls: Vec<String> = self
                .theme_store
                .loaded_previews
                .keys()
                .filter(|u| !self.theme_textures.contains_key(*u))
                .cloned()
                .collect();
            for url in pending_urls {
                if let Some(img) = self.theme_store.loaded_previews.remove(&url) {
                    let size = [img.width() as usize, img.height() as usize];
                    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                    let tex = ctx.load_texture(
                        format!("theme_img_{url}"),
                        color_img,
                        egui::TextureOptions::LINEAR,
                    );
                    self.theme_textures.insert(url, tex);
                }
            }
        }

        // Escape closes profile overlays or returns from Widget Library detail view
        if !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.profile_editor.is_some() {
                self.profile_editor = None;
            } else if self.profile_switcher_open {
                self.profile_switcher_open = false;
            } else if self.active_tab == NavTab::Library && self.selected_library_plugin.is_some() {
                self.selected_library_plugin = None;
                self.selected_screenshot_idx = 0;
            }
        }

        // Editor keyboard shortcuts when not typing in a text field
        if self.active_tab == NavTab::Display && !ctx.wants_keyboard_input() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.selected_widget_id = None;
                self.drag_state = None;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
            {
                if let Some(id) = self.selected_widget_id {
                    self.remove_widget(id);
                }
            }
            if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Z)) {
                self.undo_layout();
            }
        }

        // Match UI repaint rate to drag state, open HDMI monitor window, or live preview FPS (30 FPS max)
        let max_fps = self.config.device.model.profile().max_fps;
        let eff_fps = self.config.device.fps.clamp(1, max_fps);
        let monitor_live = self.config.device.model == DisplayModel::MonitorWindow
            && self.config.device.monitor_window_open;
        let repaint_ms = if self.drag_state.is_some() {
            16
        } else if monitor_live || (self.active_tab == NavTab::Display && eff_fps > 3) {
            (1000 / u64::from(eff_fps)).clamp(33, 300)
        } else {
            300
        };
        ctx.request_repaint_after(Duration::from_millis(repaint_ms));

        // Only upload preview texture to GPU when the render thread actually produced a newer frame
        let next_frame = self.preview.lock().ok().and_then(|guard| {
            let (gen, img) = guard.as_ref()?;
            if *gen != self.last_preview_gen {
                Some((*gen, Arc::clone(img)))
            } else {
                None
            }
        });
        if let Some((gen, img)) = next_frame {
            self.last_preview_gen = gen;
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

        let lang = self.lang();
        let dev_status = self.status.lock().map(|s| s.clone()).unwrap_or_default();
        let weather_state = self.weather.borrow().clone();
        let bambu_state = self.bambu.borrow().clone();
        let wow_state = self.wow.borrow().clone();
        let live_page_id = self
            .active_page_live
            .lock()
            .map(|v| *v)
            .unwrap_or(self.config.editor.active_page_id);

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
                    // Quick Display Target selector in top bar
                    let mut top_model_changed = false;
                    let (cw_top, ch_top) = self.config.device.canvas_size();
                    let top_sel_text = format!(
                        "{}  {}×{}",
                        self.config.device.model.profile().short_name,
                        cw_top,
                        ch_top
                    );
                    egui::ComboBox::from_id_salt("top_display_model")
                        .selected_text(
                            egui::RichText::new(top_sel_text)
                                .size(11.5)
                                .monospace()
                                .color(TEXT_PRIMARY),
                        )
                        .width(205.0)
                        .show_ui(ui, |ui| {
                            for m in DisplayModel::ALL {
                                let p = m.profile();
                                let lbl = format!("{}  ({})", m.label(lang), p.transport);
                                if ui
                                    .selectable_value(&mut self.config.device.model, m, lbl)
                                    .changed()
                                {
                                    top_model_changed = true;
                                }
                            }
                        });
                    if top_model_changed {
                        self.selected_widget_id = None;
                        self.undo_stack.clear();
                        self.push_config(true);
                    }

                    ui.add_space(8.0);
                    let web_st = self.web_status.lock().map(|s| s.clone()).unwrap_or_default();
                    let (led_col, status_txt) = match self.config.device.model {
                        DisplayModel::WebDisplay => {
                            if web_st.running {
                                let v = web_st.viewers.to_string();
                                (ACCENT, i18n::t_args(lang, "displays.web_status_live", &[("viewers", &v)]))
                            } else {
                                (STATUS_AMBER, i18n::t(lang, "displays.web_status_starting"))
                            }
                        }
                        DisplayModel::MonitorWindow => {
                            if self.config.device.monitor_window_open {
                                (ACCENT, i18n::t(lang, "displays.monitor_active_badge"))
                            } else {
                                (STATUS_AMBER, i18n::t(lang, "app.status.preview_mode"))
                            }
                        }
                        _ => {
                            if dev_status.connected {
                                let frames = dev_status.frames_sent.to_string();
                                (
                                    ACCENT,
                                    i18n::t_args(lang, "app.status.connected", &[("frames", &frames)]),
                                )
                            } else {
                                (STATUS_AMBER, i18n::t(lang, "app.status.preview_mode"))
                            }
                        }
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

        // 2. Left Navigation Sidebar (clean top nav + bottom Settings & Profile dock)
        egui::SidePanel::left("nav_rail")
            .exact_width(196.0)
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
                    NavTab::Library,
                    NavIcon::Library,
                    &i18n::t(lang, "nav.widgets"),
                );
                nav_item(
                    ui,
                    &mut self.active_tab,
                    NavTab::Themes,
                    NavIcon::Themes,
                    &i18n::t(lang, "nav.themes"),
                );

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(2.0);
                    let active_profile = self.profile_store.active_profile().clone();
                    if sidebar_profile_button(
                        ui,
                        &active_profile,
                        self.profile_switcher_open,
                        &i18n::t(lang, "profiles.label"),
                    ) {
                        self.profile_switcher_open = !self.profile_switcher_open;
                    }
                    ui.add_space(6.0);
                    nav_item(
                        ui,
                        &mut self.active_tab,
                        NavTab::Settings,
                        NavIcon::Settings,
                        &i18n::t(lang, "nav.settings"),
                    );
                    ui.add_space(8.0);
                    hairline_divider(ui);
                });
            });

        // 3. Right Context Sidebar (Widget Library <-> Widget Inspector) on Display Editor tab
        if self.active_tab == NavTab::Display {
            egui::SidePanel::right("editor_sidebar")
                .exact_width(292.0)
                .resizable(false)
                .frame(
                    egui::Frame::none()
                        .fill(BG_CHROME)
                        .inner_margin(egui::Margin::symmetric(14.0, 16.0))
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_HAIRLINE)),
                )
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.render_editor_right_sidebar(
                                ui,
                                &weather_state,
                                &bambu_state,
                                &wow_state,
                            );
                        });
                });
        }

        // 4. Main Content Canvas
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_CANVAS)
                    .inner_margin(egui::Margin::symmetric(22.0, 18.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.active_tab {
                        NavTab::Display => self.render_display_tab(ctx, ui, live_page_id),
                        NavTab::Library => self.render_library_tab(ui, &weather_state),
                        NavTab::Themes => self.render_themes_tab(ui),
                        NavTab::Settings => {
                            self.render_settings_tab(ui, &bambu_state, &wow_state)
                        }
                    });
            });

        // 5. Floating Drag Ghost while dragging a widget from the right sidebar
        self.handle_library_drag_overlay(ctx);

        // 6. Profile Switcher & Profile Editor overlays
        self.render_profile_windows(ctx);

        // 7. Secondary Borderless HDMI / Monitor Display Window (if active)
        self.render_monitor_viewport(ctx);
    }
}

impl MiraApp {
    fn handle_library_drag_overlay(&mut self, ctx: &egui::Context) {
        let Some(EditorDrag::FromLibrary { kind }) = self.drag_state.clone() else {
            return;
        };

        let pointer_pos = ctx.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
        let released = ctx.input(|i| i.pointer.primary_released());
        let primary_down = ctx.input(|i| i.pointer.primary_down());

        if let Some(pos) = pointer_pos {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);

            // Draw floating mini-card following pointer
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("editor_drag_ghost"));
            let painter = ctx.layer_painter(layer);
            let ghost_rect = egui::Rect::from_center_size(pos, egui::vec2(150.0, 44.0));
            painter.rect(
                ghost_rect,
                egui::Rounding::same(3.0),
                egui::Color32::from_rgba_unmultiplied(16, 40, 34, 230),
                egui::Stroke::new(1.5_f32, ACCENT),
            );
            painter.text(
                ghost_rect.center(),
                egui::Align2::CENTER_CENTER,
                kind.label(self.lang()),
                egui::FontId::proportional(12.5),
                TEXT_PRIMARY,
            );

            // Highlight target snap cell if hovering over the live preview
            if let Some(preview_rect) = self.last_preview_rect {
                let ori = self.config.device.orientation;
                let (cw, ch) = self.config.device.canvas_size();
                let grid_rect = inner_grid_rect(preview_rect, cw, ch);
                if preview_rect.contains(pos) {
                    let (cols, rows) = editor::grid_dims(ori);
                    let cell_w = grid_rect.width() / cols as f32;
                    let cell_h = grid_rect.height() / rows as f32;
                    let (dw, dh) = kind.default_size(ori);
                    let gx = ((pos.x - grid_rect.left()) / cell_w - (dw as f32 * 0.5)).round() as i32;
                    let gy = ((pos.y - grid_rect.top()) / cell_h - (dh as f32 * 0.5)).round() as i32;

                    let widgets = self.config.editor.active_page().widgets_for(ori);
                    if let Some((sx, sy, sw, sh)) =
                        editor::find_best_slot(widgets, ori, None, kind, gx, gy, dw, dh)
                    {
                        let snap_r = cell_to_screen(grid_rect, ori, (sx, sy, sw, sh));
                        painter.rect(
                            snap_r,
                            0.0,
                            egui::Color32::from_rgba_unmultiplied(46, 230, 166, 36),
                            egui::Stroke::new(2.0_f32, ACCENT),
                        );
                        if released {
                            self.drag_state = None;
                            self.add_widget_at(kind, gx, gy);
                            return;
                        }
                    } else {
                        painter.rect(
                            grid_rect,
                            0.0,
                            egui::Color32::from_rgba_unmultiplied(240, 72, 72, 24),
                            egui::Stroke::new(1.5_f32, STATUS_RED),
                        );
                        if released {
                            let msg = i18n::t(self.lang(), "editor.no_space");
                            self.editor_notice = Some((msg, Instant::now()));
                            self.drag_state = None;
                            return;
                        }
                    }
                }
            }
        }

        if released || !primary_down {
            self.drag_state = None;
        }
    }

    fn render_editor_right_sidebar(
        &mut self,
        ui: &mut egui::Ui,
        weather_state: &WeatherState,
        bambu_state: &BambuState,
        wow_state: &WowState,
    ) {
        let ori = self.config.device.orientation;
        let selected_valid = self.selected_widget_id.filter(|id| {
            self.config
                .editor
                .active_page()
                .widgets_for(ori)
                .iter()
                .any(|w| w.id == *id)
        });
        self.selected_widget_id = selected_valid;

        if let Some(sel_id) = selected_valid {
            self.render_widget_inspector(ui, sel_id, weather_state, bambu_state, wow_state);
        } else {
            self.render_widget_library(ui);
        }
    }

    fn render_widget_library(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        let ori = self.config.device.orientation;

        ui.label(
            egui::RichText::new(i18n::t(lang, "editor.library_title"))
                .size(16.0)
                .strong()
                .color(TEXT_PRIMARY),
        );
        ui.add(
            egui::Label::new(
                egui::RichText::new(i18n::t(lang, "editor.library_subtitle"))
                    .size(11.5)
                    .color(TEXT_SECONDARY),
            )
            .wrap(),
        );
        ui.add_space(10.0);

        let installed_kinds: Vec<WidgetKind> = WidgetKind::ALL
            .into_iter()
            .filter(|k| self.config.is_widget_kind_installed(*k))
            .collect();

        if installed_kinds.is_empty() {
            surface_panel(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(i18n::t(lang, "library.editor_empty_installed"))
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    )
                    .wrap(),
                );
                ui.add_space(8.0);
                if ui
                    .button(i18n::t(lang, "library.open_library"))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.active_tab = NavTab::Library;
                }
            });
            return;
        }

        for kind in installed_kinds {
            let (dw, dh) = kind.default_size(ori);
            let card_w = ui.available_width();
            let card_h = 94.0;
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(card_w, card_h), egui::Sense::click_and_drag());
            let hovered = response.hovered();
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }

            // Plus button area in bottom-right corner
            let add_rect = egui::Rect::from_min_size(
                egui::pos2(rect.right() - 30.0, rect.bottom() - 28.0),
                egui::vec2(22.0, 20.0),
            );
            let add_hovered = ui
                .ctx()
                .input(|i| i.pointer.hover_pos().map_or(false, |p| add_rect.contains(p)));

            if response.drag_started() && !add_hovered {
                self.drag_state = Some(EditorDrag::FromLibrary { kind });
            } else if response.clicked() && add_hovered {
                self.add_widget_at(kind, 0, 0);
            }

            let p = ui.painter();
            p.rect(
                rect,
                egui::Rounding::same(4.0),
                if hovered { BG_ELEVATED } else { BG_SURFACE },
                egui::Stroke::new(1.0_f32, if hovered { ACCENT_EDGE } else { BORDER_HAIRLINE }),
            );

            // Tech Noir mini-preview box inside top of card
            let preview_box = egui::Rect::from_min_max(
                rect.min + egui::vec2(8.0, 8.0),
                egui::pos2(rect.right() - 8.0, rect.top() + 58.0),
            );
            draw_widget_mini_preview(p, preview_box, kind);

            // Title + grid size tag + quick add button
            p.text(
                egui::pos2(rect.left() + 10.0, rect.bottom() - 18.0),
                egui::Align2::LEFT_CENTER,
                kind.label(lang),
                egui::FontId::proportional(12.5),
                TEXT_PRIMARY,
            );
            p.text(
                egui::pos2(add_rect.left() - 8.0, rect.bottom() - 18.0),
                egui::Align2::RIGHT_CENTER,
                format!("{dw}×{dh}"),
                egui::FontId::monospace(10.5),
                TEXT_MUTED,
            );

            p.rect(
                add_rect,
                egui::Rounding::same(2.0),
                if add_hovered { ACCENT_TINT } else { BG_CHROME },
                egui::Stroke::new(
                    1.0_f32,
                    if add_hovered { ACCENT } else { BORDER_ACTIVE },
                ),
            );
            let ac = add_rect.center();
            let plus_stroke = egui::Stroke::new(1.4_f32, if add_hovered { ACCENT } else { TEXT_PRIMARY });
            p.line_segment([egui::pos2(ac.x - 4.0, ac.y), egui::pos2(ac.x + 4.0, ac.y)], plus_stroke);
            p.line_segment([egui::pos2(ac.x, ac.y - 4.0), egui::pos2(ac.x, ac.y + 4.0)], plus_stroke);

            ui.add_space(6.0);
        }
    }

    fn render_widget_inspector(
        &mut self,
        ui: &mut egui::Ui,
        sel_id: u64,
        weather_state: &WeatherState,
        bambu_state: &BambuState,
        wow_state: &WowState,
    ) {
        let lang = self.lang();
        let ori = self.config.device.orientation;
        let (cols, rows) = editor::grid_dims(ori);

        let Some(inst_copy) = self
            .config
            .editor
            .active_page()
            .widgets_for(ori)
            .iter()
            .find(|w| w.id == sel_id)
            .cloned()
        else {
            self.selected_widget_id = None;
            return;
        };

        // Back button to return to Widget Library
        if ui
            .button(i18n::t(lang, "editor.back_to_library"))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            self.selected_widget_id = None;
            return;
        }

        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(inst_copy.kind.label(lang))
                .size(16.0)
                .strong()
                .color(TEXT_PRIMARY),
        );
        ui.add(
            egui::Label::new(
                egui::RichText::new(inst_copy.kind.description(lang))
                    .size(11.5)
                    .color(TEXT_SECONDARY),
            )
            .wrap(),
        );

        ui.add_space(12.0);
        hairline_divider(ui);
        ui.add_space(12.0);

        // 1. Position & Size steppers
        ui.label(
            egui::RichText::new(i18n::t(lang, "editor.layout_section"))
                .size(12.5)
                .strong()
                .color(TEXT_PRIMARY),
        );
        ui.add_space(6.0);

        let (min_w, min_h) = inst_copy.kind.min_size(ori);
        let mut target_rect = (inst_copy.x, inst_copy.y, inst_copy.w, inst_copy.h);
        let mut rect_changed = false;

        if let Some(nx) = grid_stepper_row(
            ui,
            &i18n::t(lang, "editor.pos_x"),
            target_rect.0,
            0,
            cols.saturating_sub(target_rect.2),
        ) {
            target_rect.0 = nx;
            rect_changed = true;
        }
        if let Some(ny) = grid_stepper_row(
            ui,
            &i18n::t(lang, "editor.pos_y"),
            target_rect.1,
            0,
            rows.saturating_sub(target_rect.3),
        ) {
            target_rect.1 = ny;
            rect_changed = true;
        }
        if let Some(nw) = grid_stepper_row(
            ui,
            &i18n::t(lang, "editor.size_w"),
            target_rect.2,
            min_w,
            cols.saturating_sub(target_rect.0),
        ) {
            target_rect.2 = nw;
            rect_changed = true;
        }
        if let Some(nh) = grid_stepper_row(
            ui,
            &i18n::t(lang, "editor.size_h"),
            target_rect.3,
            min_h,
            rows.saturating_sub(target_rect.1),
        ) {
            target_rect.3 = nh;
            rect_changed = true;
        }

        if rect_changed {
            let widgets = self.config.editor.active_page().widgets_for(ori);
            if editor::can_place(widgets, ori, Some(sel_id), target_rect) {
                let snap = widgets.to_vec();
                self.push_undo_snapshot(snap);
                if let Some(item) = self
                    .config
                    .editor
                    .active_page_mut()
                    .widgets_for_mut(ori)
                    .iter_mut()
                    .find(|w| w.id == sel_id)
                {
                    item.x = target_rect.0;
                    item.y = target_rect.1;
                    item.w = target_rect.2;
                    item.h = target_rect.3;
                }
                self.push_config(true);
            }
        }

        ui.add_space(12.0);
        hairline_divider(ui);
        ui.add_space(12.0);

        // 2. Context-aware Widget Settings
        ui.label(
            egui::RichText::new(i18n::t(lang, "editor.widget_options"))
                .size(12.5)
                .strong()
                .color(TEXT_PRIMARY),
        );
        ui.add_space(8.0);

        let mut cfg_changed = false;
        let mut cfg_immediate = false;

        match inst_copy.kind {
            WidgetKind::Clock => {
                let mut show_sec = inst_copy.show_seconds;
                if setting_toggle_row(
                    ui,
                    &i18n::t(lang, "editor.show_seconds"),
                    &i18n::t(lang, "editor.show_seconds_desc"),
                    &mut show_sec,
                ) {
                    if let Some(item) = self
                        .config
                        .editor
                        .active_page_mut()
                        .widgets_for_mut(ori)
                        .iter_mut()
                        .find(|w| w.id == sel_id)
                    {
                        item.show_seconds = show_sec;
                    }
                    cfg_changed = true;
                    cfg_immediate = true;
                }
            }
            WidgetKind::Weather => {
                ui.label(
                    egui::RichText::new(i18n::t(lang, "widgets.city_label"))
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );
                let w = ui.available_width();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.config.weather.city)
                            .desired_width(w)
                            .hint_text(i18n::t(lang, "widgets.city_hint")),
                    )
                    .changed()
                {
                    cfg_changed = true;
                }
                if let Some(temp) = weather_state.temperature_c {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}: {:.1}°C ({})",
                            weather_state.city,
                            temp,
                            weather_state.condition_label(lang)
                        ))
                        .size(11.5)
                        .monospace()
                        .color(ACCENT),
                    );
                } else if let Some(err) = &weather_state.last_error {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(i18n::t_args(
                                lang,
                                "widgets.weather_error",
                                &[("error", err)],
                            ))
                            .size(11.0)
                            .color(STATUS_AMBER),
                        )
                        .wrap(),
                    );
                }
            }
            WidgetKind::Sysmon => {
                let mut show_trace = inst_copy.show_trace;
                if setting_toggle_row(
                    ui,
                    &i18n::t(lang, "editor.show_trace"),
                    &i18n::t(lang, "editor.show_trace_desc"),
                    &mut show_trace,
                ) {
                    if let Some(item) = self
                        .config
                        .editor
                        .active_page_mut()
                        .widgets_for_mut(ori)
                        .iter_mut()
                        .find(|w| w.id == sel_id)
                    {
                        item.show_trace = show_trace;
                    }
                    cfg_changed = true;
                    cfg_immediate = true;
                }
            }
            WidgetKind::Media => {
                let mut compact = inst_copy.compact;
                if setting_toggle_row(
                    ui,
                    &i18n::t(lang, "editor.compact_media"),
                    &i18n::t(lang, "editor.compact_media_desc"),
                    &mut compact,
                ) {
                    if let Some(item) = self
                        .config
                        .editor
                        .active_page_mut()
                        .widgets_for_mut(ori)
                        .iter_mut()
                        .find(|w| w.id == sel_id)
                    {
                        item.compact = compact;
                    }
                    cfg_changed = true;
                    cfg_immediate = true;
                }
            }
            WidgetKind::Image => {
                ui.label(
                    egui::RichText::new(i18n::t(lang, "editor.image_file"))
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(i18n::t(lang, "display.choose_file"))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Images / GIF", &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
                            .pick_file()
                        {
                            if let Some(item) = self
                                .config
                                .editor
                                .active_page_mut()
                                .widgets_for_mut(ori)
                                .iter_mut()
                                .find(|w| w.id == sel_id)
                            {
                                item.image_path = Some(path);
                            }
                            cfg_changed = true;
                            cfg_immediate = true;
                        }
                    }
                    if inst_copy.image_path.is_some()
                        && ui
                            .button(i18n::t(lang, "display.remove"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                    {
                        if let Some(item) = self
                            .config
                            .editor
                            .active_page_mut()
                            .widgets_for_mut(ori)
                            .iter_mut()
                            .find(|w| w.id == sel_id)
                        {
                            item.image_path = None;
                        }
                        cfg_changed = true;
                        cfg_immediate = true;
                    }
                });
                if let Some(p) = &inst_copy.image_path {
                    let fname = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.display().to_string());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(fname)
                                .size(11.0)
                                .monospace()
                                .color(ACCENT),
                        )
                        .wrap(),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "editor.image_none"))
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                }

                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(i18n::t(lang, "editor.image_fit"))
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );
                ui.add_space(4.0);
                let mut fit = inst_copy.image_fit;
                ui.horizontal(|ui| {
                    if ui
                        .selectable_value(&mut fit, ImageFit::Cover, i18n::t(lang, "editor.fit_cover"))
                        .changed()
                        || ui
                            .selectable_value(
                                &mut fit,
                                ImageFit::Contain,
                                i18n::t(lang, "editor.fit_contain"),
                            )
                            .changed()
                    {
                        if let Some(item) = self
                            .config
                            .editor
                            .active_page_mut()
                            .widgets_for_mut(ori)
                            .iter_mut()
                            .find(|w| w.id == sel_id)
                        {
                            item.image_fit = fit;
                        }
                        cfg_changed = true;
                        cfg_immediate = true;
                    }
                });
            }
            WidgetKind::BambuLab => {
                if setting_toggle_row(
                    ui,
                    &i18n::t(lang, "editor.enable_plugin"),
                    &i18n::t(lang, "editor.enable_plugin_desc"),
                    &mut self.config.bambulab.enabled,
                ) {
                    cfg_changed = true;
                    cfg_immediate = true;
                }
                if self.config.bambulab.enabled {
                    ui.add_space(6.0);
                    let w = ui.available_width();
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "settings.bambu_name"))
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    );
                    cfg_changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.config.bambulab.printer_name)
                                .desired_width(w),
                        )
                        .changed();
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "settings.bambu_ip"))
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    );
                    cfg_changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.config.bambulab.ip)
                                .desired_width(w)
                                .hint_text(i18n::t(lang, "settings.bambu_ip_hint")),
                        )
                        .changed();
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "settings.bambu_serial"))
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    );
                    cfg_changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.config.bambulab.serial)
                                .desired_width(w),
                        )
                        .changed();
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "settings.bambu_access_code"))
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    );
                    cfg_changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.config.bambulab.access_code)
                                .password(true)
                                .desired_width(w),
                        )
                        .changed();

                    ui.add_space(4.0);
                    let st_lbl = bambu_state.status_label(lang);
                    let col = if bambu_state.connected {
                        ACCENT
                    } else {
                        STATUS_AMBER
                    };
                    status_badge(ui, col, &format!("{st_lbl}  {}%", bambu_state.mc_percent));
                }
            }
            WidgetKind::Wow => {
                if setting_toggle_row(
                    ui,
                    &i18n::t(lang, "editor.enable_plugin"),
                    &i18n::t(lang, "editor.enable_plugin_desc"),
                    &mut self.config.wow.enabled,
                ) {
                    cfg_changed = true;
                    cfg_immediate = true;
                }
                if self.config.wow.enabled {
                    ui.add_space(6.0);
                    if setting_toggle_row(
                        ui,
                        &i18n::t(lang, "settings.wow_pixel_title"),
                        &i18n::t(lang, "settings.wow_pixel_desc"),
                        &mut self.config.wow.pixel_bridge_enabled,
                    ) {
                        cfg_changed = true;
                        cfg_immediate = true;
                    }
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "settings.wow_saved_vars"))
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    );
                    let w = ui.available_width();
                    cfg_changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut self.config.wow.saved_variables_path)
                                .desired_width(w),
                        )
                        .changed();
                    if ui.button(i18n::t(lang, "settings.wow_browse")).clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("Lua SavedVariables", &["lua"])
                            .pick_file()
                        {
                            self.config.wow.saved_variables_path = p.display().to_string();
                            cfg_changed = true;
                            cfg_immediate = true;
                        }
                    }
                    ui.add_space(4.0);
                    status_badge(
                        ui,
                        if wow_state.source != crate::plugins::wow::WowDataSource::None {
                            ACCENT
                        } else {
                            STATUS_AMBER
                        },
                        &format!(
                            "{}  {}",
                            wow_state.source.badge_label(lang),
                            format_gold(wow_state.money_copper)
                        ),
                    );
                }
            }
        }

        if cfg_changed {
            self.push_config(cfg_immediate);
        }

        ui.add_space(16.0);
        hairline_divider(ui);
        ui.add_space(12.0);

        let remove_btn = egui::Button::new(
            egui::RichText::new(i18n::t(lang, "editor.remove_widget"))
                .size(12.5)
                .color(STATUS_RED),
        )
        .fill(egui::Color32::from_rgb(34, 16, 18))
        .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(90, 32, 36)))
        .min_size(egui::vec2(ui.available_width(), 32.0));
        if ui
            .add(remove_btn)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            self.remove_widget(sel_id);
        }
    }

    fn render_display_tab(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        live_page_id: u64,
    ) {
        let lang = self.lang();
        let ori = self.config.device.orientation;
        let (cols, rows) = editor::grid_dims(ori);

        page_header(
            ui,
            &i18n::t(lang, "editor.title"),
            &i18n::t(lang, "editor.subtitle"),
        );
        ui.add_space(10.0);

        // Pages Strip: Prebuilt pages + Custom pages + "+ New Page"
        let page_summaries: Vec<(u64, String, bool, bool)> = self
            .config
            .editor
            .pages
            .iter()
            .filter(|p| p.is_available(&self.config))
            .map(|p| (p.id, p.display_name(lang), p.builtin.is_some(), p.in_carousel))
            .collect();

        let mut page_switched = false;
        ui.horizontal_wrapped(|ui| {
            for (pid, pname, is_prebuilt, _) in &page_summaries {
                let selected = self.config.editor.active_page_id == *pid;
                let tag = if *is_prebuilt {
                    pname.clone()
                } else {
                    format!("◆ {pname}")
                };
                let btn = egui::Button::new(
                    egui::RichText::new(tag)
                        .size(12.5)
                        .color(if selected { TEXT_PRIMARY } else { TEXT_SECONDARY }),
                )
                .fill(if selected { ACCENT_TINT } else { BG_SURFACE })
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    if selected { ACCENT } else { BORDER_HAIRLINE },
                ))
                .rounding(egui::Rounding::same(3.0));
                if ui
                    .add(btn)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                    && !selected
                {
                    self.config.editor.active_page_id = *pid;
                    self.selected_widget_id = None;
                    self.undo_stack.clear();
                    page_switched = true;
                }
            }

            let new_btn = egui::Button::new(
                egui::RichText::new(i18n::t(lang, "pages.new_page"))
                    .size(12.0)
                    .color(ACCENT),
            )
            .fill(BG_CHROME)
            .stroke(egui::Stroke::new(1.0_f32, ACCENT_EDGE))
            .rounding(egui::Rounding::same(3.0));
            if ui
                .add(new_btn)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.create_custom_page();
            }
        });
        if page_switched {
            self.push_config(true);
        }

        ui.add_space(8.0);

        let active_is_prebuilt = self.config.editor.active_page().builtin.is_some();
        let active_id = self.config.editor.active_page_id;
        let live_page_name = self
            .config
            .editor
            .page_by_id(live_page_id)
            .unwrap_or_else(|| self.config.editor.active_page())
            .display_name(lang);

        // Interactive Live Preview Hardware Bezel Editor
        egui::Frame::none()
            .fill(egui::Color32::from_rgb(7, 8, 10))
            .inner_margin(egui::Margin::same(14.0))
            .rounding(egui::Rounding::same(4.0))
            .stroke(egui::Stroke::new(1.0_f32, BORDER_ACTIVE))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let (led, _) = ui.allocate_exact_size(egui::vec2(6.0, 6.0), egui::Sense::hover());
                    ui.painter().rect_filled(led, 0.0, ACCENT);
                    let page_up = live_page_name.to_uppercase();
                    ui.label(
                        egui::RichText::new(i18n::t_args(
                            lang,
                            "display.live_badge",
                            &[("view", &page_up)],
                        ))
                        .size(11.5)
                        .monospace()
                        .color(ACCENT),
                    );
                    let kind_badge = if active_is_prebuilt {
                        i18n::t(lang, "pages.prebuilt_badge")
                    } else {
                        i18n::t(lang, "pages.custom_badge")
                    };
                    let (cw, ch) = self.config.device.canvas_size();
                    ui.label(
                        egui::RichText::new(format!("{kind_badge}  {cw}×{ch}  {cols}×{rows}"))
                            .size(11.0)
                            .monospace()
                            .color(TEXT_MUTED),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !active_is_prebuilt {
                            let del_btn = egui::Button::new(
                                egui::RichText::new(i18n::t(lang, "pages.delete_page"))
                                    .size(11.5)
                                    .color(STATUS_RED),
                            )
                            .fill(egui::Color32::from_rgb(34, 16, 18))
                            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(90, 32, 36)));
                            if ui
                                .add(del_btn)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.delete_custom_page(active_id);
                            }
                        } else if ui
                            .button(i18n::t(lang, "pages.reset_page"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.reset_active_page();
                        }

                        if !self.undo_stack.is_empty()
                            && ui
                                .button(i18n::t(lang, "editor.undo"))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        {
                            self.undo_layout();
                        }
                        if self.config.dashboard.carousel_enabled
                            && ui.button(i18n::t(lang, "display.next_dashboard")).clicked()
                        {
                            self.carousel_skip.fetch_add(1, Ordering::Relaxed);
                        }
                    });
                });

                // Inline page rename bar for Custom pages
                if !active_is_prebuilt {
                    ui.add_space(6.0);
                    let mut name_changed = false;
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(i18n::t(lang, "pages.name_label"))
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                        );
                        let page = self.config.editor.active_page_mut();
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut page.name)
                                    .desired_width(220.0),
                            )
                            .changed()
                        {
                            name_changed = true;
                        }
                    });
                    if name_changed {
                        self.push_config(false);
                    }
                }

                if let Some((notice, _)) = &self.editor_notice {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(notice).size(11.5).color(STATUS_AMBER));
                }

                ui.add_space(10.0);

                if let Some(tex) = &self.preview_tex {
                    let avail_w = ui.available_width().min(860.0);
                    let tex_size = tex.size_vec2();
                    let aspect = (tex_size.y / tex_size.x.max(1.0)).max(0.2);
                    let max_h = 420.0_f32;
                    let (draw_w, draw_h) = if ori == Orientation::Portrait || avail_w * aspect > max_h {
                        let w = (max_h / aspect).min(avail_w);
                        (w, w * aspect)
                    } else {
                        (avail_w, avail_w * aspect)
                    };

                    let (preview_rect, resp) = ui.allocate_exact_size(
                        egui::vec2(draw_w, draw_h),
                        egui::Sense::click_and_drag(),
                    );
                    self.last_preview_rect = Some(preview_rect);

                    let painter = ui.painter();
                    painter.image(
                        tex.id(),
                        preview_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                    painter.rect_stroke(
                        preview_rect,
                        0.0,
                        egui::Stroke::new(1.0_f32, BORDER_HAIRLINE),
                    );

                    // Every page (Prebuilt & Custom) is directly editable in the Live Preview!
                    if !self.config.dashboard.carousel_enabled || live_page_id == self.config.editor.active_page_id {
                        self.interact_with_grid(ctx, painter, preview_rect, resp.hovered());
                    }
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

        ui.columns(2, |cols_ui| {
            surface_panel(&mut cols_ui[0], |ui| {
                panel_heading(ui, &i18n::t(lang, "display.carousel_card"));
                ui.add_space(8.0);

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
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "pages.in_carousel"))
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_space(4.0);
                    let available_flags: Vec<bool> = self
                        .config
                        .editor
                        .pages
                        .iter()
                        .map(|p| p.is_available(&self.config))
                        .collect();
                    let active_count = self
                        .config
                        .editor
                        .pages
                        .iter()
                        .enumerate()
                        .filter(|(i, p)| available_flags[*i] && p.in_carousel)
                        .count();
                    ui.horizontal_wrapped(|ui| {
                        for (idx, page) in self.config.editor.pages.iter_mut().enumerate() {
                            if !available_flags[idx] {
                                continue;
                            }
                            let label = page.display_name(lang);
                            let mut inc = page.in_carousel;
                            if ui.checkbox(&mut inc, label).changed() {
                                if inc || active_count > 1 {
                                    page.in_carousel = inc;
                                    changed = true;
                                    immediate = true;
                                }
                            }
                        }
                    });
                }
            });

            surface_panel(&mut cols_ui[1], |ui| {
                panel_heading(ui, &i18n::t(lang, "display.panel_card"));
                ui.add_space(8.0);

                // Target Display selector + model summary
                let active_model = self.config.device.model;
                let profile = active_model.profile();
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "displays.target_label"))
                            .size(12.5)
                            .color(TEXT_SECONDARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("panel_display_model")
                            .selected_text(active_model.label(lang))
                            .width(210.0)
                            .show_ui(ui, |ui| {
                                for m in DisplayModel::ALL {
                                    if ui
                                        .selectable_value(
                                            &mut self.config.device.model,
                                            m,
                                            m.label(lang),
                                        )
                                        .changed()
                                    {
                                        self.selected_widget_id = None;
                                        self.undo_stack.clear();
                                        changed = true;
                                        immediate = true;
                                    }
                                }
                            });
                    });
                });
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(self.config.device.model.description(lang))
                            .size(11.0)
                            .color(TEXT_MUTED),
                    )
                    .wrap(),
                );
                ui.add_space(8.0);
                hairline_divider(ui);
                ui.add_space(8.0);

                // Context-specific controls for the active display model
                if profile.supports_resolution_preset {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(i18n::t(lang, "displays.resolution_preset"))
                                .size(12.5)
                                .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("display_res_preset")
                                .selected_text(self.config.device.resolution_preset.label())
                                .width(210.0)
                                .show_ui(ui, |ui| {
                                    for p in DisplayResolutionPreset::ALL {
                                        if ui
                                            .selectable_value(
                                                &mut self.config.device.resolution_preset,
                                                p,
                                                p.label(),
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                            immediate = true;
                                        }
                                    }
                                });
                        });
                    });
                    ui.add_space(6.0);
                }

                // Turing USB-Serial COM port selector
                if profile.supports_serial_port {
                    if !self.serial_ports_scanned {
                        self.serial_ports = list_serial_ports();
                        self.serial_ports_scanned = true;
                    }
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(i18n::t(lang, "displays.serial_port"))
                                .size(12.5)
                                .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(i18n::t(lang, "displays.serial_refresh"))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.serial_ports = list_serial_ports();
                            }
                            let selected_label = if self.config.device.serial_port.is_empty() {
                                i18n::t(lang, "displays.serial_auto")
                            } else {
                                self.config.device.serial_port.clone()
                            };
                            egui::ComboBox::from_id_salt("turing_serial_port")
                                .selected_text(selected_label)
                                .width(175.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_value(
                                            &mut self.config.device.serial_port,
                                            String::new(),
                                            i18n::t(lang, "displays.serial_auto"),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                        immediate = true;
                                    }
                                    if self.serial_ports.is_empty() {
                                        ui.label(
                                            egui::RichText::new(i18n::t(lang, "displays.serial_none"))
                                                .size(11.0)
                                                .color(TEXT_MUTED),
                                        );
                                    }
                                    for sp in &self.serial_ports {
                                        let suffix = if sp.product.is_empty() {
                                            String::new()
                                        } else {
                                            format!(" ({})", sp.product)
                                        };
                                        let tag = if sp.likely_turing { " ★" } else { "" };
                                        let label = format!("{}{suffix}{tag}", sp.port_name);
                                        if ui
                                            .selectable_value(
                                                &mut self.config.device.serial_port,
                                                sp.port_name.clone(),
                                                label,
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                            immediate = true;
                                        }
                                    }
                                });
                        });
                    });
                    ui.add_space(6.0);
                }

                // HDMI / Secondary Monitor Window controls
                if self.config.device.model == DisplayModel::MonitorWindow {
                    let is_open = self.config.device.monitor_window_open;
                    let btn_txt = if is_open {
                        i18n::t(lang, "displays.monitor_close")
                    } else {
                        i18n::t(lang, "displays.monitor_open")
                    };
                    let btn = egui::Button::new(
                        egui::RichText::new(btn_txt)
                            .size(13.0)
                            .strong()
                            .color(if is_open { TEXT_PRIMARY } else { egui::Color32::from_rgb(8, 12, 10) }),
                    )
                    .fill(if is_open {
                        egui::Color32::from_rgb(40, 22, 24)
                    } else {
                        ACCENT
                    })
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if is_open { STATUS_RED } else { ACCENT },
                    ))
                    .min_size(egui::vec2(ui.available_width(), 32.0));
                    if ui
                        .add(btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.config.device.monitor_window_open = !is_open;
                        changed = true;
                        immediate = true;
                    }
                    ui.add_space(8.0);
                    if setting_toggle_row(
                        ui,
                        &i18n::t(lang, "displays.monitor_fullscreen"),
                        &i18n::t(lang, "displays.monitor_fullscreen_desc"),
                        &mut self.config.device.monitor_fullscreen,
                    ) {
                        changed = true;
                        immediate = true;
                    }
                    if setting_toggle_row(
                        ui,
                        &i18n::t(lang, "displays.monitor_topmost"),
                        &i18n::t(lang, "displays.monitor_topmost_desc"),
                        &mut self.config.device.monitor_always_on_top,
                    ) {
                        changed = true;
                        immediate = true;
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(i18n::t(lang, "displays.monitor_pos"))
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::DragValue::new(&mut self.config.device.monitor_pos[1])
                                        .speed(10.0)
                                        .prefix("Y: "),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            if ui
                                .add(
                                    egui::DragValue::new(&mut self.config.device.monitor_pos[0])
                                        .speed(10.0)
                                        .prefix("X: "),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(i18n::t(lang, "displays.monitor_hint"))
                                .size(11.0)
                                .color(TEXT_MUTED),
                        )
                        .wrap(),
                    );
                    ui.add_space(6.0);
                }

                // Browser / Tablet Local Web Stream controls
                if self.config.device.model == DisplayModel::WebDisplay {
                    let wst = self.web_status.lock().map(|s| s.clone()).unwrap_or_default();
                    let primary_url = wst
                        .lan_url
                        .clone()
                        .unwrap_or_else(|| {
                            if wst.local_url.is_empty() {
                                format!("http://127.0.0.1:{}", self.config.device.web_port.max(1024))
                            } else {
                                wst.local_url.clone()
                            }
                        });

                    egui::Frame::none()
                        .fill(BG_INPUT)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_ACTIVE))
                        .rounding(egui::Rounding::same(4.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(&primary_url)
                                    .size(13.0)
                                    .monospace()
                                    .strong()
                                    .color(ACCENT),
                            );
                            if wst.lan_url.is_some() && !wst.local_url.is_empty() {
                                ui.label(
                                    egui::RichText::new(format!("Local: {}", wst.local_url))
                                        .size(11.0)
                                        .monospace()
                                        .color(TEXT_MUTED),
                                );
                            }
                            if let Some(err) = &wst.last_error {
                                ui.label(
                                    egui::RichText::new(err)
                                        .size(11.0)
                                        .color(STATUS_RED),
                                );
                            }
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .button(i18n::t(lang, "displays.web_copy_url"))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    ui.output_mut(|o| o.copied_text = primary_url.clone());
                                    self.web_copy_notice = Some(Instant::now());
                                }
                                if ui
                                    .button(i18n::t(lang, "displays.web_open_browser"))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    ctx.open_url(egui::OpenUrl::new_tab(&primary_url));
                                }
                            });
                            if let Some(ts) = self.web_copy_notice {
                                if ts.elapsed() < Duration::from_secs(3) {
                                    ui.label(
                                        egui::RichText::new(i18n::t(lang, "displays.web_copied"))
                                            .size(11.0)
                                            .color(ACCENT),
                                    );
                                }
                            }
                        });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(i18n::t(lang, "displays.web_port"))
                                .size(12.5)
                                .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let mut port_val = self.config.device.web_port.max(1024);
                            if ui
                                .add(egui::DragValue::new(&mut port_val).range(1024..=65535))
                                .changed()
                            {
                                self.config.device.web_port = port_val;
                                changed = true;
                                immediate = true;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    if setting_toggle_row(
                        ui,
                        &i18n::t(lang, "displays.web_allow_lan"),
                        &i18n::t(lang, "displays.web_allow_lan_desc"),
                        &mut self.config.device.web_allow_lan,
                    ) {
                        changed = true;
                        immediate = true;
                    }
                    ui.add_space(6.0);
                }

                if profile.supports_sleep {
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
                }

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
                            self.selected_widget_id = None;
                            self.undo_stack.clear();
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
                            self.selected_widget_id = None;
                            self.undo_stack.clear();
                            changed = true;
                            immediate = true;
                        }
                    });
                });

                ui.add_space(6.0);
                if profile.supports_brightness {
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.config.device.brightness, 0..=100)
                                .text(i18n::t(lang, "display.brightness")),
                        )
                        .changed();
                }
                changed |= ui
                    .add(
                        egui::Slider::new(&mut self.config.device.fps, 1..=profile.max_fps)
                            .text(i18n::t(lang, "display.fps")),
                    )
                    .changed();
                if matches!(
                    self.config.device.model,
                    DisplayModel::MiraboxD69 | DisplayModel::WebDisplay
                ) {
                    changed |= ui
                        .add(
                            egui::Slider::new(&mut self.config.device.jpeg_quality, 30..=95)
                                .text(i18n::t(lang, "display.jpeg_quality")),
                        )
                        .changed();
                }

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

    fn interact_with_grid(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        preview_rect: egui::Rect,
        hovered_preview: bool,
    ) {
        let ori = self.config.device.orientation;
        let (cols, rows) = editor::grid_dims(ori);
        let (cw, ch) = self.config.device.canvas_size();
        let grid_rect = inner_grid_rect(preview_rect, cw, ch);
        let cell_w = grid_rect.width() / cols as f32;
        let cell_h = grid_rect.height() / rows as f32;

        let pointer_pos = ctx.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));
        let pressed = ctx.input(|i| i.pointer.primary_pressed());
        let down = ctx.input(|i| i.pointer.primary_down());
        let released = ctx.input(|i| i.pointer.primary_released());

        // Subtle grid intersection marks when hovering, dragging, or a widget is selected
        let show_grid =
            hovered_preview || self.drag_state.is_some() || self.selected_widget_id.is_some();
        if show_grid {
            let tick_col = egui::Color32::from_rgba_unmultiplied(102, 112, 126, 90);
            for gy in 0..=rows {
                for gx in 0..=cols {
                    let cx = grid_rect.left() + gx as f32 * cell_w;
                    let cy = grid_rect.top() + gy as f32 * cell_h;
                    painter.line_segment(
                        [egui::pos2(cx - 2.5, cy), egui::pos2(cx + 2.5, cy)],
                        egui::Stroke::new(1.0_f32, tick_col),
                    );
                    painter.line_segment(
                        [egui::pos2(cx, cy - 2.5), egui::pos2(cx, cy + 2.5)],
                        egui::Stroke::new(1.0_f32, tick_col),
                    );
                }
            }
        }

        let widgets_snapshot = self
            .config
            .editor
            .active_page()
            .widgets_for(ori)
            .to_vec();

        // Hit-test resize handles on currently selected widget first
        let mut hovered_handle: Option<(u64, ResizeEdge)> = None;
        if self.drag_state.is_none() {
            if let (Some(sel_id), Some(pos)) = (self.selected_widget_id, pointer_pos) {
                if let Some(inst) = widgets_snapshot.iter().find(|w| w.id == sel_id) {
                    let wr = cell_to_screen(grid_rect, ori, (inst.x, inst.y, inst.w, inst.h));
                    if let Some(edge) = hit_test_resize_handle(wr, pos) {
                        hovered_handle = Some((sel_id, edge));
                    }
                }
            }
        }

        // Hit-test widget body
        let hovered_widget = if self.drag_state.is_none() && hovered_handle.is_none() {
            pointer_pos.and_then(|pos| {
                if !grid_rect.contains(pos) {
                    return None;
                }
                widgets_snapshot.iter().rev().find_map(|inst| {
                    let wr = cell_to_screen(grid_rect, ori, (inst.x, inst.y, inst.w, inst.h));
                    wr.contains(pos).then_some(inst.id)
                })
            })
        } else {
            None
        };

        // Cursor feedback
        if let Some((_, edge)) = hovered_handle {
            ctx.set_cursor_icon(resize_cursor(edge));
        } else if matches!(self.drag_state, Some(EditorDrag::Resize { .. })) {
            if let Some(EditorDrag::Resize { edge, .. }) = self.drag_state {
                ctx.set_cursor_icon(resize_cursor(edge));
            }
        } else if matches!(self.drag_state, Some(EditorDrag::Move { .. })) {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if hovered_widget.is_some() {
            ctx.set_cursor_icon(egui::CursorIcon::Grab);
        }

        // Start Move or Resize on press inside preview
        if pressed && self.drag_state.is_none() {
            if let Some(pos) = pointer_pos {
                if let Some((sel_id, edge)) = hovered_handle {
                    if let Some(inst) = widgets_snapshot.iter().find(|w| w.id == sel_id) {
                        self.drag_state = Some(EditorDrag::Resize {
                            id: sel_id,
                            edge,
                            orig_rect: (inst.x, inst.y, inst.w, inst.h),
                            snapshot_before: widgets_snapshot.clone(),
                            resized: false,
                        });
                    }
                } else if let Some(hit_id) = hovered_widget {
                    self.selected_widget_id = Some(hit_id);
                    if let Some(inst) = widgets_snapshot.iter().find(|w| w.id == hit_id) {
                        let col = ((pos.x - grid_rect.left()) / cell_w).floor() as i32;
                        let row = ((pos.y - grid_rect.top()) / cell_h).floor() as i32;
                        self.drag_state = Some(EditorDrag::Move {
                            id: hit_id,
                            orig_rect: (inst.x, inst.y, inst.w, inst.h),
                            grab_col_off: col - inst.x as i32,
                            grab_row_off: row - inst.y as i32,
                            snapshot_before: widgets_snapshot.clone(),
                            moved: false,
                        });
                    }
                } else if preview_rect.contains(pos) {
                    self.selected_widget_id = None;
                }
            }
        }

        // Active Move / Resize live update
        let mut live_config_changed = false;
        let mut commit_undo: Option<Vec<WidgetInstance>> = None;
        let mut finish_drag = false;

        if let Some(pos) = pointer_pos {
            let cur_col = ((pos.x - grid_rect.left()) / cell_w).floor() as i32;
            let cur_row = ((pos.y - grid_rect.top()) / cell_h).floor() as i32;

            match &mut self.drag_state {
                Some(EditorDrag::Move {
                    id,
                    orig_rect,
                    grab_col_off,
                    grab_row_off,
                    snapshot_before,
                    moved,
                }) => {
                    let target_id = *id;
                    let (_, _, w, h) = *orig_rect;
                    let (nx, ny) = editor::clamp_pos(
                        ori,
                        cur_col - *grab_col_off,
                        cur_row - *grab_row_off,
                        w,
                        h,
                    );
                    let proposed = (nx, ny, w, h);
                    let widgets = self.config.editor.active_page_mut().widgets_for_mut(ori);
                    if editor::can_place(widgets, ori, Some(target_id), proposed) {
                        if let Some(inst) = widgets.iter_mut().find(|i| i.id == target_id) {
                            if (inst.x, inst.y) != (nx, ny) {
                                inst.x = nx;
                                inst.y = ny;
                                *moved = true;
                                live_config_changed = true;
                            }
                        }
                    } else {
                        let bad_r = cell_to_screen(grid_rect, ori, proposed);
                        painter.rect(
                            bad_r,
                            0.0,
                            egui::Color32::from_rgba_unmultiplied(240, 72, 72, 28),
                            egui::Stroke::new(1.5_f32, STATUS_RED),
                        );
                    }
                    if released || !down {
                        if *moved {
                            commit_undo = Some(std::mem::take(snapshot_before));
                        }
                        finish_drag = true;
                    }
                }
                Some(EditorDrag::Resize {
                    id,
                    edge,
                    orig_rect,
                    snapshot_before,
                    resized,
                }) => {
                    let target_id = *id;
                    let kind = self
                        .config
                        .editor
                        .active_page()
                        .widgets_for(ori)
                        .iter()
                        .find(|i| i.id == target_id)
                        .map(|i| i.kind);
                    if let Some(kind) = kind {
                        let proposed = editor::compute_resize_rect(
                            *orig_rect, *edge, cur_col, cur_row, kind, ori,
                        );
                        let widgets = self.config.editor.active_page_mut().widgets_for_mut(ori);
                        if editor::can_place(widgets, ori, Some(target_id), proposed) {
                            if let Some(inst) = widgets.iter_mut().find(|i| i.id == target_id) {
                                if (inst.x, inst.y, inst.w, inst.h) != proposed {
                                    inst.x = proposed.0;
                                    inst.y = proposed.1;
                                    inst.w = proposed.2;
                                    inst.h = proposed.3;
                                    *resized = true;
                                    live_config_changed = true;
                                }
                            }
                        } else {
                            let bad_r = cell_to_screen(grid_rect, ori, proposed);
                            painter.rect(
                                bad_r,
                                0.0,
                                egui::Color32::from_rgba_unmultiplied(240, 72, 72, 24),
                                egui::Stroke::new(1.5_f32, STATUS_RED),
                            );
                        }
                    }
                    if released || !down {
                        if *resized {
                            commit_undo = Some(std::mem::take(snapshot_before));
                        }
                        finish_drag = true;
                    }
                }
                _ => {}
            }
        }

        if let Some(prev) = commit_undo {
            self.push_undo_snapshot(prev);
        }
        if finish_drag {
            self.drag_state = None;
            self.push_config(true);
        } else if live_config_changed {
            self.push_config(false);
        }

        // Paint hover / selection borders & machined resize handles
        for inst in self.config.editor.active_page().widgets_for(ori) {
            let wr = cell_to_screen(grid_rect, ori, (inst.x, inst.y, inst.w, inst.h));
            let is_selected = self.selected_widget_id == Some(inst.id);
            let is_hovered = hovered_widget == Some(inst.id);

            if is_selected {
                painter.rect(
                    wr,
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(46, 230, 166, 14),
                    egui::Stroke::new(1.75_f32, ACCENT),
                );
                // Size badge top-right inside selected widget
                let tag = format!("{}×{}", inst.w, inst.h);
                let tag_rect = egui::Rect::from_min_size(
                    egui::pos2(wr.right() - 34.0, wr.top() + 3.0),
                    egui::vec2(30.0, 16.0),
                );
                painter.rect_filled(tag_rect, 2.0, ACCENT_TINT);
                painter.text(
                    tag_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    tag,
                    egui::FontId::monospace(10.0),
                    ACCENT,
                );
                draw_resize_handles(painter, wr);
            } else if is_hovered {
                painter.rect(
                    wr,
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 8),
                    egui::Stroke::new(1.0_f32, BORDER_ACTIVE),
                );
            }
        }
    }

    fn render_library_tab(&mut self, ui: &mut egui::Ui, weather_state: &WeatherState) {
        if let Some(selected_id) = self.selected_library_plugin.clone() {
            self.render_library_detail(ui, &selected_id, weather_state);
        } else {
            self.render_library_browse(ui);
        }
    }

    fn render_library_browse(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();

        // Header + Refresh action
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                page_header(
                    ui,
                    &i18n::t(lang, "library.title"),
                    &i18n::t(lang, "library.subtitle"),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let refresh_lbl = if self.library_store.loading_catalog {
                    i18n::t(lang, "library.syncing")
                } else {
                    i18n::t(lang, "library.refresh")
                };
                if ui
                    .add_enabled(
                        !self.library_store.loading_catalog,
                        egui::Button::new(
                            egui::RichText::new(refresh_lbl)
                                .size(12.0)
                                .color(TEXT_PRIMARY),
                        ),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.library_store.refresh_catalog();
                }
            });
        });

        ui.add_space(14.0);

        // Search + Category filter toolbar
        surface_panel(ui, |ui| {
            ui.horizontal(|ui| {
                let avail = ui.available_width();
                let show_repo = avail >= 520.0;
                let reserve = if show_repo { 270.0 } else { 36.0 };
                let search_w = (avail - reserve).clamp(180.0, 360.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.library_search)
                        .desired_width(search_w)
                        .hint_text(i18n::t(lang, "library.search_hint")),
                );
                if !self.library_search.is_empty()
                    && ui
                        .small_button("×")
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                {
                    self.library_search.clear();
                }
                if show_repo {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(i18n::t(lang, "library.repo_label"))
                                .size(11.0)
                                .monospace()
                                .color(TEXT_MUTED),
                        );
                    });
                }
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for filter in LibraryFilter::ALL {
                    let active = self.library_filter == filter;
                    let btn = egui::Button::new(
                        egui::RichText::new(i18n::t(lang, filter.label_key()))
                            .size(12.0)
                            .color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }),
                    )
                    .fill(if active { ACCENT_TINT } else { BG_ELEVATED })
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if active { ACCENT_EDGE } else { BORDER_HAIRLINE },
                    ))
                    .rounding(egui::Rounding::same(3.0));
                    if ui
                        .add(btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.library_filter = filter;
                    }
                }
            });
        });

        // Status / offline notices
        if let Some((msg, ok)) = &self.library_store.status_notice {
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(msg)
                    .size(12.0)
                    .monospace()
                    .color(if *ok { ACCENT } else { STATUS_RED }),
            );
        }

        if let Some(err) = &self.library_store.catalog_error {
            ui.add_space(10.0);
            let msg = if self.library_store.registry.is_some() {
                i18n::t_args(lang, "library.cached_notice", &[("error", err)])
            } else {
                i18n::t_args(lang, "library.offline_error", &[("error", err)])
            };
            ui.label(
                egui::RichText::new(msg)
                    .size(12.0)
                    .color(STATUS_AMBER),
            );
        }

        ui.add_space(14.0);

        let Some(registry) = self.library_store.registry.clone() else {
            surface_panel(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "library.loading_catalog"))
                            .size(13.0)
                            .color(TEXT_SECONDARY),
                    );
                });
            });
            return;
        };

        let raw_base = registry.raw_base_url.as_str();
        let filtered: Vec<&PluginEntry> = registry
            .plugins
            .iter()
            .filter(|entry| {
                let installed = entry.is_installed(&self.config);
                self.library_filter.matches(entry, installed)
                    && entry.matches_query(&self.library_search, lang)
            })
            .collect();

        if filtered.is_empty() {
            surface_panel(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "library.empty_search"))
                            .size(13.0)
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_space(8.0);
                    if ui
                        .button(i18n::t(lang, "library.reset_filters"))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.library_search.clear();
                        self.library_filter = LibraryFilter::All;
                    }
                    ui.add_space(12.0);
                });
            });
            return;
        }

        // Request icons for visible cards asynchronously
        for entry in &filtered {
            if !entry.icon.is_empty() {
                let icon_url = entry.resolve_asset_url(raw_base, &entry.icon);
                self.library_store.ensure_image_requested(&icon_url);
            }
        }

        // Responsive 2-column grid of plugin cards
        let avail_w = ui.available_width();
        let cols = if avail_w >= 790.0 { 2 } else { 1 };
        let gap = 12.0;
        let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(280.0);
        let inner_w = (card_w - 30.0).max(240.0);

        let mut open_detail_id: Option<String> = None;
        let mut install_entry: Option<PluginEntry> = None;
        let mut uninstall_entry: Option<PluginEntry> = None;
        let mut add_kind: Option<WidgetKind> = None;

        for row in filtered.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for entry in row {
                    let installed = entry.is_installed(&self.config);
                    let installing = self.library_store.installing_ids.contains(&entry.id);
                    let icon_url = entry.resolve_asset_url(raw_base, &entry.icon);
                    let icon_tex = self.library_textures.get(&icon_url).cloned();

                    egui::Frame::none()
                        .fill(BG_SURFACE)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_HAIRLINE))
                        .rounding(egui::Rounding::same(4.0))
                        .inner_margin(egui::Margin::same(14.0))
                        .show(ui, |ui| {
                            // Explicit vertical container (Frame inherits horizontal_top layout!)
                            ui.allocate_ui_with_layout(
                                egui::vec2(inner_w, 0.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.set_width(inner_w);
                                    ui.set_max_width(inner_w);

                                    // 1. Header row: Icon + Title/Author + Status Badge
                                    ui.horizontal(|ui| {
                                        let icon_resp = draw_plugin_icon(ui, icon_tex.as_ref(), 46.0);
                                        if icon_resp.clicked() {
                                            open_detail_id = Some(entry.id.clone());
                                        }
                                        ui.add_space(6.0);
                                        let meta_w = (inner_w - 58.0).max(140.0);
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(meta_w, 46.0),
                                            egui::Layout::top_down(egui::Align::LEFT),
                                            |ui| {
                                                ui.set_width(meta_w);
                                                ui.horizontal(|ui| {
                                                    let title_w = (meta_w - 112.0).max(90.0);
                                                    ui.allocate_ui_with_layout(
                                                        egui::vec2(title_w, 22.0),
                                                        egui::Layout::left_to_right(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.set_max_width(title_w);
                                                            let name_resp = ui
                                                                .add(
                                                                    egui::Label::new(
                                                                        egui::RichText::new(
                                                                            entry.display_name(lang),
                                                                        )
                                                                        .size(14.5)
                                                                        .strong()
                                                                        .color(TEXT_PRIMARY),
                                                                    )
                                                                    .truncate()
                                                                    .sense(egui::Sense::click()),
                                                                )
                                                                .on_hover_cursor(
                                                                    egui::CursorIcon::PointingHand,
                                                                );
                                                            if name_resp.clicked() {
                                                                open_detail_id =
                                                                    Some(entry.id.clone());
                                                            }
                                                        },
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            let (col, txt) = if installed {
                                                                (
                                                                    ACCENT,
                                                                    i18n::t(
                                                                        lang,
                                                                        "library.badge_installed",
                                                                    ),
                                                                )
                                                            } else {
                                                                (
                                                                    STATUS_AMBER,
                                                                    i18n::t(
                                                                        lang,
                                                                        "library.badge_available",
                                                                    ),
                                                                )
                                                            };
                                                            status_badge(ui, col, &txt);
                                                        },
                                                    );
                                                });
                                                ui.add_space(2.0);
                                                ui.label(
                                                    egui::RichText::new(i18n::t_args(
                                                        lang,
                                                        "library.by_author",
                                                        &[
                                                            ("author", &entry.author),
                                                            ("version", &entry.version),
                                                        ],
                                                    ))
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(TEXT_MUTED),
                                                );
                                            },
                                        );
                                    });

                                    ui.add_space(10.0);

                                    // 2. Full-width Short Description text block (consistent row height)
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(inner_w, 38.0),
                                        egui::Layout::top_down(egui::Align::LEFT),
                                        |ui| {
                                            ui.set_width(inner_w);
                                            ui.set_min_height(38.0);
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(entry.short_desc(lang))
                                                        .size(12.2)
                                                        .color(TEXT_SECONDARY),
                                                )
                                                .wrap(),
                                            );
                                        },
                                    );

                                    // 3. Compact tag strip
                                    if !entry.tags.is_empty() {
                                        ui.add_space(6.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                                            for tag in entry.tags.iter().take(4) {
                                                egui::Frame::none()
                                                    .fill(BG_ELEVATED)
                                                    .stroke(egui::Stroke::new(
                                                        1.0_f32,
                                                        BORDER_HAIRLINE,
                                                    ))
                                                    .rounding(egui::Rounding::same(2.0))
                                                    .inner_margin(egui::Margin::symmetric(5.0, 2.0))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            egui::RichText::new(tag)
                                                                .size(10.0)
                                                                .monospace()
                                                                .color(TEXT_MUTED),
                                                        );
                                                    });
                                            }
                                        });
                                    }

                                    ui.add_space(10.0);
                                    hairline_divider(ui);
                                    ui.add_space(8.0);

                                    // 4. Footer action row (clean, never collides with tags)
                                    ui.horizontal(|ui| {
                                        if ui
                                            .button(i18n::t(lang, "library.details"))
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            open_detail_id = Some(entry.id.clone());
                                        }

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if !installed {
                                                    let lbl = if installing {
                                                        i18n::t(lang, "library.installing")
                                                    } else {
                                                        i18n::t(lang, "library.install")
                                                    };
                                                    let btn = egui::Button::new(
                                                        egui::RichText::new(lbl)
                                                            .size(12.0)
                                                            .color(TEXT_PRIMARY),
                                                    )
                                                    .fill(ACCENT_TINT)
                                                    .stroke(egui::Stroke::new(
                                                        1.0_f32,
                                                        ACCENT_EDGE,
                                                    ))
                                                    .rounding(egui::Rounding::same(3.0));
                                                    if ui
                                                        .add_enabled(!installing, btn)
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        install_entry = Some((*entry).clone());
                                                    }
                                                } else {
                                                    if let Some(kind) = entry.widget_kind() {
                                                        let btn = egui::Button::new(
                                                            egui::RichText::new(i18n::t(
                                                                lang,
                                                                "library.use_in_editor",
                                                            ))
                                                            .size(12.0)
                                                            .color(TEXT_PRIMARY),
                                                        )
                                                        .fill(BG_ELEVATED)
                                                        .stroke(egui::Stroke::new(
                                                            1.0_f32,
                                                            BORDER_ACTIVE,
                                                        ))
                                                        .rounding(egui::Rounding::same(3.0));
                                                        if ui
                                                            .add(btn)
                                                            .on_hover_cursor(
                                                                egui::CursorIcon::PointingHand,
                                                            )
                                                            .clicked()
                                                        {
                                                            add_kind = Some(kind);
                                                        }
                                                    }
                                                    if ui
                                                        .button(
                                                            egui::RichText::new(i18n::t(
                                                                lang,
                                                                "library.uninstall",
                                                            ))
                                                            .size(11.5)
                                                            .color(STATUS_RED),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        uninstall_entry = Some((*entry).clone());
                                                    }
                                                }
                                            },
                                        );
                                    });
                                },
                            );
                        });
                }
            });
            ui.add_space(gap);
        }

        if let Some(id) = open_detail_id {
            self.selected_library_plugin = Some(id);
            self.selected_screenshot_idx = 0;
        }
        if let Some(entry) = install_entry {
            self.library_store
                .install_plugin(entry, raw_base.to_string());
        }
        if let Some(entry) = uninstall_entry {
            self.uninstall_library_widget(&entry);
        }
        if let Some(kind) = add_kind {
            self.active_tab = NavTab::Display;
            self.add_widget_at(kind, 0, 0);
        }
    }

    fn render_library_detail(
        &mut self,
        ui: &mut egui::Ui,
        plugin_id: &str,
        weather_state: &WeatherState,
    ) {
        let lang = self.lang();
        let Some(registry) = self.library_store.registry.clone() else {
            self.selected_library_plugin = None;
            return;
        };
        let Some(entry) = registry
            .plugins
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
        else {
            self.selected_library_plugin = None;
            return;
        };

        let raw_base = registry.raw_base_url.clone();
        let installed = entry.is_installed(&self.config);
        let installing = self.library_store.installing_ids.contains(&entry.id);

        // Request icon + all gallery screenshots asynchronously
        let icon_url = entry.resolve_asset_url(&raw_base, &entry.icon);
        self.library_store.ensure_image_requested(&icon_url);
        for shot in &entry.screenshots {
            let shot_url = entry.resolve_asset_url(&raw_base, &shot.path);
            self.library_store.ensure_image_requested(&shot_url);
        }

        // Top back navigation strip
        let mut go_back = false;
        ui.horizontal(|ui| {
            if ui
                .button(i18n::t(lang, "library.back"))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                go_back = true;
            }
            if let Some((msg, ok)) = &self.library_store.status_notice {
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(msg)
                        .size(12.0)
                        .monospace()
                        .color(if *ok { ACCENT } else { STATUS_RED }),
                );
            }
        });
        if go_back {
            self.selected_library_plugin = None;
            self.selected_screenshot_idx = 0;
            return;
        }

        ui.add_space(12.0);

        // Hero Header Surface
        let mut do_install = false;
        let mut do_uninstall = false;
        let mut do_open_folder = false;
        let mut do_add_to_editor: Option<WidgetKind> = None;
        let mut do_open_settings = false;

        surface_panel(ui, |ui| {
            // Top identity band: Icon + Title/Badge/Meta
            ui.horizontal(|ui| {
                let icon_tex = self.library_textures.get(&icon_url);
                draw_plugin_icon(ui, icon_tex, 60.0);
                ui.add_space(12.0);
                let title_w = (ui.available_width()).max(200.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(title_w, 60.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(title_w);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(entry.display_name(lang))
                                    .size(20.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.add_space(8.0);
                            let (col, txt) = if installed {
                                (ACCENT, i18n::t(lang, "library.badge_installed"))
                            } else {
                                (STATUS_AMBER, i18n::t(lang, "library.badge_available"))
                            };
                            status_badge(ui, col, &txt);
                        });
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(i18n::t_args(
                                lang,
                                "library.by_author",
                                &[("author", &entry.author), ("version", &entry.version)],
                            ))
                            .size(11.5)
                            .monospace()
                            .color(TEXT_MUTED),
                        );
                    },
                );
            });

            // Full-width Short Description text block
            ui.add_space(10.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(entry.short_desc(lang))
                        .size(13.0)
                        .color(TEXT_SECONDARY),
                )
                .wrap(),
            );

            ui.add_space(12.0);
            hairline_divider(ui);
            ui.add_space(10.0);

            // Clean responsive action bar (install/uninstall available for every widget)
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                if !installed {
                    let lbl = if installing {
                        i18n::t(lang, "library.installing")
                    } else {
                        i18n::t(lang, "library.install")
                    };
                    let btn = egui::Button::new(
                        egui::RichText::new(lbl)
                            .size(13.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    )
                    .min_size(egui::vec2(132.0, 30.0))
                    .fill(ACCENT_TINT)
                    .stroke(egui::Stroke::new(1.0_f32, ACCENT))
                    .rounding(egui::Rounding::same(3.0));
                    if ui
                        .add_enabled(!installing, btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        do_install = true;
                    }
                } else {
                    if let Some(kind) = entry.widget_kind() {
                        let add_btn = egui::Button::new(
                            egui::RichText::new(i18n::t(lang, "library.use_in_editor"))
                                .size(12.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                        )
                        .min_size(egui::vec2(124.0, 28.0))
                        .fill(ACCENT_TINT)
                        .stroke(egui::Stroke::new(1.0_f32, ACCENT_EDGE))
                        .rounding(egui::Rounding::same(3.0));
                        if ui
                            .add(add_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            do_add_to_editor = Some(kind);
                        }
                    }
                    if entry.optional
                        && ui
                            .button(i18n::t(lang, "library.configure"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                    {
                        do_open_settings = true;
                    }
                    if self.library_store.installed_ids.contains(&entry.id)
                        && ui
                            .button(i18n::t(lang, "library.open_folder"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                    {
                        do_open_folder = true;
                    }
                    if ui
                        .button(
                            egui::RichText::new(i18n::t(lang, "library.uninstall"))
                                .color(STATUS_RED),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        do_uninstall = true;
                    }
                }
            });
        });

        ui.add_space(16.0);

        // Screenshot Gallery
        if !entry.screenshots.is_empty() {
            if self.selected_screenshot_idx >= entry.screenshots.len() {
                self.selected_screenshot_idx = 0;
            }
            let total_shots = entry.screenshots.len();
            let active_shot = &entry.screenshots[self.selected_screenshot_idx];
            let active_url = entry.resolve_asset_url(&raw_base, &active_shot.path);

            surface_panel(ui, |ui| {
                ui.horizontal(|ui| {
                    panel_heading(ui, &i18n::t(lang, "library.gallery_title"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let cur_s = (self.selected_screenshot_idx + 1).to_string();
                        let tot_s = total_shots.to_string();
                        ui.label(
                            egui::RichText::new(i18n::t_args(
                                lang,
                                "library.gallery_counter",
                                &[("current", &cur_s), ("total", &tot_s)],
                            ))
                            .size(11.5)
                            .monospace()
                            .color(TEXT_MUTED),
                        );
                    });
                });
                ui.add_space(10.0);

                // Framed active screenshot (exact aspect-fitted rect, zero scroll expansion)
                let max_w = (ui.available_width() - 8.0).min(860.0).max(260.0);
                let frame_h = (max_w * (480.0 / 1280.0)).clamp(150.0, 330.0);
                let shot_size = egui::vec2(max_w, frame_h);

                egui::Frame::none()
                    .fill(BG_INPUT)
                    .stroke(egui::Stroke::new(1.0_f32, BORDER_ACTIVE))
                    .rounding(egui::Rounding::same(3.0))
                    .inner_margin(egui::Margin::same(4.0))
                    .show(ui, |ui| {
                        let sense = if total_shots > 1 {
                            egui::Sense::click()
                        } else {
                            egui::Sense::hover()
                        };
                        let (rect, resp) = ui.allocate_exact_size(shot_size, sense);
                        if total_shots > 1 {
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.clicked() {
                                self.selected_screenshot_idx =
                                    (self.selected_screenshot_idx + 1) % total_shots;
                            }
                        }
                        let p = ui.painter();
                        if let Some(tex) = self.library_textures.get(&active_url) {
                            let tex_sz = tex.size_vec2();
                            let scale = (rect.width() / tex_sz.x).min(rect.height() / tex_sz.y);
                            let draw_sz = tex_sz * scale;
                            let img_rect = egui::Rect::from_center_size(rect.center(), draw_sz);
                            p.image(
                                tex.id(),
                                img_rect,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                egui::Color32::WHITE,
                            );
                        } else {
                            let msg = if self.library_store.failed_images.contains(&active_url) {
                                i18n::t(lang, "library.gallery_error")
                            } else {
                                i18n::t(lang, "library.gallery_loading")
                            };
                            p.text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                msg,
                                egui::FontId::monospace(12.0),
                                TEXT_MUTED,
                            );
                        }
                    });

                ui.add_space(8.0);

                // Caption + Prev/Next controls
                ui.horizontal(|ui| {
                    if total_shots > 1
                        && ui
                            .button("‹")
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                    {
                        self.selected_screenshot_idx = if self.selected_screenshot_idx == 0 {
                            total_shots - 1
                        } else {
                            self.selected_screenshot_idx - 1
                        };
                    }
                    ui.label(
                        egui::RichText::new(active_shot.caption_for(lang))
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    );
                    if total_shots > 1 {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button("›")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                self.selected_screenshot_idx =
                                    (self.selected_screenshot_idx + 1) % total_shots;
                            }
                        });
                    }
                });

                // Clickable thumbnail strip
                if total_shots > 1 {
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                        for (idx, shot) in entry.screenshots.iter().enumerate() {
                            let is_active = idx == self.selected_screenshot_idx;
                            let thumb_url = entry.resolve_asset_url(&raw_base, &shot.path);
                            let thumb_size = egui::vec2(148.0, 56.0);
                            let (rect, resp) =
                                ui.allocate_exact_size(thumb_size, egui::Sense::click());
                            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.clicked() {
                                self.selected_screenshot_idx = idx;
                            }
                            let p = ui.painter();
                            p.rect_filled(rect, egui::Rounding::same(3.0), BG_INPUT);
                            if let Some(tex) = self.library_textures.get(&thumb_url) {
                                p.image(
                                    tex.id(),
                                    rect.shrink(2.0),
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    egui::Color32::WHITE,
                                );
                            }
                            p.rect_stroke(
                                rect,
                                egui::Rounding::same(3.0),
                                egui::Stroke::new(
                                    if is_active { 1.8_f32 } else { 1.0_f32 },
                                    if is_active {
                                        ACCENT
                                    } else if resp.hovered() {
                                        BORDER_ACTIVE
                                    } else {
                                        BORDER_HAIRLINE
                                    },
                                ),
                            );
                        }
                    });
                }
            });

            ui.add_space(14.0);
        }

        // Full Description Surface
        surface_panel(ui, |ui| {
            panel_heading(ui, &i18n::t(lang, "library.description_title"));
            ui.add_space(8.0);

            for line in entry.full_desc(lang).lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    ui.add_space(6.0);
                } else if let Some(bullet) = trimmed.strip_prefix("- ") {
                    ui.horizontal_top(|ui| {
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::vec2(10.0, 16.0), egui::Sense::hover());
                        ui.painter().rect_filled(
                            egui::Rect::from_center_size(
                                dot_rect.center(),
                                egui::vec2(4.0, 4.0),
                            ),
                            0.0,
                            ACCENT,
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(bullet)
                                    .size(12.5)
                                    .color(TEXT_PRIMARY),
                            )
                            .wrap(),
                        );
                    });
                } else {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(trimmed)
                                .size(12.5)
                                .color(TEXT_SECONDARY),
                        )
                        .wrap(),
                    );
                }
            }

            // Quick settings for installed built-in core widgets (e.g., Weather city + active toggle)
            if !entry.optional && installed {
                let mut cfg_changed = false;
                let mut cfg_immediate = false;
                match entry.widget_kind() {
                    Some(WidgetKind::Clock) => {
                        ui.add_space(10.0);
                        hairline_divider(ui);
                        ui.add_space(8.0);
                        if setting_toggle_row(
                            ui,
                            &i18n::t(lang, "library.widget_enabled"),
                            &i18n::t(lang, "library.widget_enabled_desc"),
                            &mut self.config.widgets.clock,
                        ) {
                            cfg_changed = true;
                            cfg_immediate = true;
                        }
                    }
                    Some(WidgetKind::Weather) => {
                        ui.add_space(10.0);
                        hairline_divider(ui);
                        ui.add_space(8.0);
                        if setting_toggle_row(
                            ui,
                            &i18n::t(lang, "library.widget_enabled"),
                            &i18n::t(lang, "library.widget_enabled_desc"),
                            &mut self.config.widgets.weather,
                        ) {
                            cfg_changed = true;
                            cfg_immediate = true;
                        }
                        if self.config.widgets.weather {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(i18n::t(lang, "widgets.city_label"))
                                        .size(12.5)
                                        .color(TEXT_SECONDARY),
                                );
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.config.weather.city)
                                            .desired_width(220.0)
                                            .hint_text(i18n::t(lang, "widgets.city_hint")),
                                    )
                                    .changed()
                                {
                                    cfg_changed = true;
                                }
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
                                }
                            });
                        }
                    }
                    Some(WidgetKind::Sysmon) => {
                        ui.add_space(10.0);
                        hairline_divider(ui);
                        ui.add_space(8.0);
                        if setting_toggle_row(
                            ui,
                            &i18n::t(lang, "library.widget_enabled"),
                            &i18n::t(lang, "library.widget_enabled_desc"),
                            &mut self.config.widgets.sysmon,
                        ) {
                            cfg_changed = true;
                            cfg_immediate = true;
                        }
                    }
                    Some(WidgetKind::Media) => {
                        ui.add_space(10.0);
                        hairline_divider(ui);
                        ui.add_space(8.0);
                        if setting_toggle_row(
                            ui,
                            &i18n::t(lang, "library.widget_enabled"),
                            &i18n::t(lang, "library.widget_enabled_desc"),
                            &mut self.config.widgets.media,
                        ) {
                            cfg_changed = true;
                            cfg_immediate = true;
                        }
                    }
                    _ => {}
                }
                if cfg_changed {
                    self.push_config(cfg_immediate);
                }
            }
        });

        // Included Package Files section (especially helpful for WoW MiraD69Bridge addon!)
        if !entry.files.is_empty() {
            ui.add_space(14.0);
            surface_panel(ui, |ui| {
                panel_heading(ui, &i18n::t(lang, "library.files_title"));
                ui.add_space(6.0);
                if self.library_store.installed_ids.contains(&entry.id) {
                    if let Ok(dir) = plugin_install_dir(&entry.id) {
                        let dir_str = dir.display().to_string();
                        ui.label(
                            egui::RichText::new(i18n::t_args(
                                lang,
                                "library.local_path",
                                &[("path", &dir_str)],
                            ))
                            .size(11.0)
                            .monospace()
                            .color(ACCENT),
                        );
                        ui.add_space(6.0);
                    }
                }
                for f in &entry.files {
                    ui.label(
                        egui::RichText::new(format!("  {}", f.target))
                            .size(11.5)
                            .monospace()
                            .color(TEXT_SECONDARY),
                    );
                }
            });
        }

        // Handle deferred actions cleanly
        if do_install {
            self.library_store.install_plugin(entry.clone(), raw_base);
        }
        if do_uninstall {
            self.uninstall_library_widget(&entry);
        }
        if do_open_folder {
            if let Ok(dir) = plugin_install_dir(&entry.id) {
                if let Err(err) = open_folder_in_os(&dir) {
                    self.library_store.status_notice = Some((err.to_string(), false));
                }
            }
        }
        if let Some(kind) = do_add_to_editor {
            self.active_tab = NavTab::Display;
            self.add_widget_at(kind, 0, 0);
        }
        if do_open_settings {
            self.active_tab = NavTab::Settings;
        }
    }

    fn render_themes_tab(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();

        // Header + Refresh action
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                page_header(
                    ui,
                    &i18n::t(lang, "themes.title"),
                    &i18n::t(lang, "themes.subtitle"),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let lbl = if self.theme_store.loading_catalog {
                    i18n::t(lang, "library.syncing")
                } else {
                    i18n::t(lang, "library.refresh")
                };
                if ui
                    .add_enabled(
                        !self.theme_store.loading_catalog,
                        egui::Button::new(egui::RichText::new(lbl).size(12.0).color(TEXT_PRIMARY)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.theme_store.refresh_catalog();
                }
            });
        });

        ui.add_space(14.0);

        // Filter bar + Repo source label
        surface_panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for filter in ThemeFilter::ALL {
                    let active = self.theme_filter == filter;
                    let btn = egui::Button::new(
                        egui::RichText::new(i18n::t(lang, filter.label_key()))
                            .size(12.0)
                            .color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }),
                    )
                    .fill(if active { ACCENT_TINT } else { BG_ELEVATED })
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if active { ACCENT_EDGE } else { BORDER_HAIRLINE },
                    ))
                    .rounding(egui::Rounding::same(3.0));
                    if ui
                        .add(btn)
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.theme_filter = filter;
                    }
                }
                if ui.available_width() >= 250.0 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(i18n::t(lang, "library.repo_label"))
                                .size(11.0)
                                .monospace()
                                .color(TEXT_MUTED),
                        );
                    });
                }
            });
        });

        if let Some((msg, ok)) = &self.theme_store.status_notice {
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(msg)
                    .size(12.0)
                    .monospace()
                    .color(if *ok { ACCENT } else { STATUS_RED }),
            );
        }

        if let Some(err) = &self.theme_store.catalog_error {
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(i18n::t_args(lang, "library.cached_notice", &[("error", err)]))
                    .size(12.0)
                    .color(STATUS_AMBER),
            );
        }

        ui.add_space(14.0);

        let Some(registry) = self.theme_store.registry.clone() else {
            return;
        };

        let raw_base = registry.raw_base_url.as_str();
        let active_id = self.config.active_theme_id.clone();

        let filtered: Vec<&ThemeEntry> = registry
            .themes
            .iter()
            .filter(|t| {
                let installed =
                    t.id == "tech-noir" || self.theme_store.installed_ids.contains(&t.id);
                self.theme_filter.matches(t, installed)
            })
            .collect();

        if filtered.is_empty() {
            surface_panel(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "themes.empty_filter"))
                            .size(13.0)
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_space(8.0);
                    if ui
                        .button(i18n::t(lang, "library.reset_filters"))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.theme_filter = ThemeFilter::All;
                    }
                    ui.add_space(12.0);
                });
            });
            return;
        }

        // Request remote preview PNGs asynchronously
        for entry in &filtered {
            if !entry.preview.is_empty() {
                let url = entry.resolve_asset_url(raw_base, &entry.preview);
                self.theme_store.ensure_preview_requested(&url);
            }
        }

        // Responsive 2-column grid of Theme Cards
        let avail_w = ui.available_width();
        let cols = if avail_w >= 790.0 { 2 } else { 1 };
        let gap = 14.0;
        let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).max(290.0);
        let inner_w = (card_w - 30.0).max(250.0);

        let mut apply_local: Option<(String, ThemeStyle, String)> = None;
        let mut download_apply: Option<ThemeEntry> = None;
        let mut uninstall_theme: Option<(String, String)> = None;

        for row in filtered.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for entry in row {
                    let is_active = entry.id == active_id;
                    let is_installed = entry.id == "tech-noir"
                        || self.theme_store.installed_ids.contains(&entry.id);
                    let is_downloading = self.theme_store.installing_ids.contains(&entry.id);
                    let preview_url = entry.resolve_asset_url(raw_base, &entry.preview);
                    let preview_tex = self.theme_textures.get(&preview_url);

                    egui::Frame::none()
                        .fill(BG_SURFACE)
                        .stroke(egui::Stroke::new(
                            if is_active { 1.4_f32 } else { 1.0_f32 },
                            if is_active { ACCENT_EDGE } else { BORDER_HAIRLINE },
                        ))
                        .rounding(egui::Rounding::same(4.0))
                        .inner_margin(egui::Margin::same(14.0))
                        .show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(inner_w, 0.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.set_width(inner_w);
                                    ui.set_max_width(inner_w);

                                    // 1. 1280x480 Aspect Theme Preview (real PNG or crisp live mockup fallback)
                                    let preview_h = (inner_w * (480.0 / 1280.0)).clamp(112.0, 185.0);
                                    let (p_rect, p_resp) = ui.allocate_exact_size(
                                        egui::vec2(inner_w, preview_h),
                                        egui::Sense::click(),
                                    );
                                    let p_resp =
                                        p_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let p = ui.painter();
                                    if let Some(tex) = preview_tex {
                                        p.rect_filled(p_rect, egui::Rounding::same(3.0), BG_INPUT);
                                        p.image(
                                            tex.id(),
                                            p_rect.shrink(1.0),
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            egui::Color32::WHITE,
                                        );
                                    } else {
                                        draw_theme_mini_preview(p, p_rect, &entry.style);
                                    }
                                    p.rect_stroke(
                                        p_rect,
                                        egui::Rounding::same(3.0),
                                        egui::Stroke::new(
                                            1.0_f32,
                                            if is_active { ACCENT } else { BORDER_ACTIVE },
                                        ),
                                    );

                                    if p_resp.clicked() && !is_active {
                                        if is_installed {
                                            apply_local = Some((
                                                entry.id.clone(),
                                                entry.style.clone(),
                                                entry.display_name(lang).to_string(),
                                            ));
                                        } else {
                                            download_apply = Some((*entry).clone());
                                        }
                                    }

                                    ui.add_space(10.0);

                                    // 2. Title + Active/Mode Status Badge
                                    ui.horizontal(|ui| {
                                        let title_w = (inner_w - 110.0).max(110.0);
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(title_w, 22.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.set_max_width(title_w);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(
                                                            entry.display_name(lang),
                                                        )
                                                        .size(15.0)
                                                        .strong()
                                                        .color(TEXT_PRIMARY),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let (col, txt) = if is_active {
                                                    (ACCENT, i18n::t(lang, "themes.badge_active"))
                                                } else if is_installed {
                                                    (
                                                        TEXT_SECONDARY,
                                                        i18n::t(lang, "themes.badge_installed"),
                                                    )
                                                } else if entry.style.is_light() {
                                                    (
                                                        STATUS_AMBER,
                                                        i18n::t(lang, "themes.mode_light"),
                                                    )
                                                } else {
                                                    (TEXT_MUTED, i18n::t(lang, "themes.mode_dark"))
                                                };
                                                status_badge(ui, col, &txt);
                                            },
                                        );
                                    });

                                    ui.add_space(4.0);

                                    // 3. Palette Swatches + Structural Style Tags
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                                        let swatches = [
                                            entry.style.void_bg,
                                            [
                                                entry.style.panel_bg[0],
                                                entry.style.panel_bg[1],
                                                entry.style.panel_bg[2],
                                            ],
                                            entry.style.text_primary,
                                            entry.style.accent,
                                            entry.style.warning,
                                        ];
                                        for c in swatches {
                                            let (sr, _) = ui.allocate_exact_size(
                                                egui::vec2(14.0, 14.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().rect(
                                                sr,
                                                egui::Rounding::same(2.0),
                                                egui::Color32::from_rgb(c[0], c[1], c[2]),
                                                egui::Stroke::new(1.0_f32, BORDER_ACTIVE),
                                            );
                                        }
                                        ui.add_space(6.0);
                                        let frame_lbl = i18n::t(
                                            lang,
                                            match entry.style.frame_style {
                                                FrameStyle::ReticleHairline => "themes.style_reticle",
                                                FrameStyle::SoftCard => "themes.style_soft_card",
                                                FrameStyle::DoubleBezel => "themes.style_double_bezel",
                                                FrameStyle::BrutalistRule => "themes.style_brutalist",
                                                FrameStyle::RyzoneHex => "themes.style_ryzone_hex",
                                                FrameStyle::LiquidChrome => "themes.style_liquid_chrome",
                                                FrameStyle::MinimalFlat => "themes.style_minimal_flat",
                                            },
                                        );
                                        let bar_lbl = i18n::t(
                                            lang,
                                            match entry.style.bar_style {
                                                BarStyle::Segmented => "themes.bar_segmented",
                                                BarStyle::SmoothSolid => "themes.bar_smooth",
                                                BarStyle::ThinRail => "themes.bar_thin_rail",
                                            },
                                        );
                                        ui.label(
                                            egui::RichText::new(format!("{frame_lbl} · {bar_lbl}"))
                                                .size(10.5)
                                                .monospace()
                                                .color(TEXT_MUTED),
                                        );
                                    });

                                    ui.add_space(8.0);

                                    // 4. Full-width Description Text Block
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(inner_w, 40.0),
                                        egui::Layout::top_down(egui::Align::LEFT),
                                        |ui| {
                                            ui.set_width(inner_w);
                                            ui.set_min_height(40.0);
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(entry.display_desc(lang))
                                                        .size(12.2)
                                                        .color(TEXT_SECONDARY),
                                                )
                                                .wrap(),
                                            );
                                        },
                                    );

                                    ui.add_space(10.0);
                                    hairline_divider(ui);
                                    ui.add_space(8.0);

                                    // 5. Footer Actions
                                    ui.horizontal(|ui| {
                                        if is_installed && entry.id != "tech-noir" {
                                            if ui
                                                .button(
                                                    egui::RichText::new(i18n::t(
                                                        lang,
                                                        "themes.uninstall",
                                                    ))
                                                    .size(11.5)
                                                    .color(STATUS_RED),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                uninstall_theme = Some((
                                                    entry.id.clone(),
                                                    entry.display_name(lang).to_string(),
                                                ));
                                            }
                                        }

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if is_active {
                                                    let btn = egui::Button::new(
                                                        egui::RichText::new(i18n::t(
                                                            lang,
                                                            "themes.active_btn",
                                                        ))
                                                        .size(12.0)
                                                        .color(ACCENT),
                                                    )
                                                    .fill(ACCENT_TINT)
                                                    .stroke(egui::Stroke::new(
                                                        1.0_f32,
                                                        ACCENT_EDGE,
                                                    ))
                                                    .rounding(egui::Rounding::same(3.0));
                                                    ui.add_enabled(false, btn);
                                                } else if is_installed {
                                                    let btn = egui::Button::new(
                                                        egui::RichText::new(i18n::t(
                                                            lang,
                                                            "themes.apply",
                                                        ))
                                                        .size(12.0)
                                                        .strong()
                                                        .color(TEXT_PRIMARY),
                                                    )
                                                    .fill(ACCENT_TINT)
                                                    .stroke(egui::Stroke::new(
                                                        1.0_f32,
                                                        ACCENT_EDGE,
                                                    ))
                                                    .rounding(egui::Rounding::same(3.0));
                                                    if ui
                                                        .add(btn)
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        apply_local = Some((
                                                            entry.id.clone(),
                                                            entry.style.clone(),
                                                            entry.display_name(lang).to_string(),
                                                        ));
                                                    }
                                                } else {
                                                    let lbl = if is_downloading {
                                                        i18n::t(lang, "themes.downloading")
                                                    } else {
                                                        i18n::t(lang, "themes.download_apply")
                                                    };
                                                    let btn = egui::Button::new(
                                                        egui::RichText::new(lbl)
                                                            .size(12.0)
                                                            .strong()
                                                            .color(TEXT_PRIMARY),
                                                    )
                                                    .fill(ACCENT_TINT)
                                                    .stroke(egui::Stroke::new(
                                                        1.0_f32,
                                                        ACCENT_EDGE,
                                                    ))
                                                    .rounding(egui::Rounding::same(3.0));
                                                    if ui
                                                        .add_enabled(!is_downloading, btn)
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        download_apply = Some((*entry).clone());
                                                    }
                                                }
                                            },
                                        );
                                    });
                                },
                            );
                        });
                }
            });
            ui.add_space(gap);
        }

        if let Some((id, style, name)) = apply_local {
            self.config.active_theme_id = id;
            self.config.theme_style = Some(style);
            self.push_config(true);
            self.theme_store.status_notice = Some((
                i18n::t_args(lang, "themes.applied_notice", &[("name", &name)]),
                true,
            ));
        }
        if let Some(entry) = download_apply {
            self.theme_store
                .download_and_install(entry, raw_base.to_string());
        }
        if let Some((id, name)) = uninstall_theme {
            match self.theme_store.uninstall_theme(&id) {
                Ok(()) => {
                    if self.config.active_theme_id == id {
                        self.config.active_theme_id = "tech-noir".to_string();
                        self.config.theme_style = Some(ThemeStyle::tech_noir());
                        self.push_config(true);
                    }
                    self.theme_store.status_notice = Some((
                        i18n::t_args(lang, "themes.removed_notice", &[("name", &name)]),
                        true,
                    ));
                }
                Err(err) => {
                    self.theme_store.status_notice = Some((err.to_string(), false));
                }
            }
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
                        if self.config.bambulab.enabled {
                            self.config
                                .mark_plugin_installed("bambu-lab", Some(WidgetKind::BambuLab));
                        } else {
                            self.config
                                .mark_plugin_uninstalled("bambu-lab", Some(WidgetKind::BambuLab));
                        }
                        changed = true;
                        immediate = true;
                    }
                });
            });

            if self.config.bambulab.enabled {
                ui.add_space(10.0);
                hairline_divider(ui);
                ui.add_space(10.0);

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
                        ui.horizontal(|ui| {
                            changed |= ui
                                .add(
                                    egui::TextEdit::singleline(
                                        &mut self.config.bambulab.access_code,
                                    )
                                    .password(true)
                                    .desired_width(260.0),
                                )
                                .changed();
                            if crate::secrets::keychain_supported_on_platform() {
                                status_badge(
                                    ui,
                                    ACCENT,
                                    &i18n::t(lang, "settings.bambu_keychain_badge"),
                                );
                            }
                        });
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
                        if self.config.wow.enabled {
                            self.config
                                .mark_plugin_installed("wow-forever", Some(WidgetKind::Wow));
                        } else {
                            self.config
                                .mark_plugin_uninstalled("wow-forever", Some(WidgetKind::Wow));
                        }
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
                        egui::RichText::new(
                            self.profile_store.active_config_path().display().to_string(),
                        )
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

    fn render_profile_windows(&mut self, ctx: &egui::Context) {
        let lang = self.lang();

        // 1. Account-style Profile Switcher Window
        if self.profile_switcher_open && self.profile_editor.is_none() {
            let mut open = self.profile_switcher_open;
            let mut switch_target: Option<String> = None;
            let mut start_edit: Option<ProfileMeta> = None;
            let mut start_create = false;

            egui::Window::new(i18n::t(lang, "profiles.switcher_title"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(204.0, -14.0))
                .min_width(356.0)
                .max_width(356.0)
                .frame(
                    egui::Frame::window(&ctx.style())
                        .fill(BG_CHROME)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_ACTIVE))
                        .rounding(egui::Rounding::same(4.0))
                        .inner_margin(egui::Margin::same(14.0)),
                )
                .show(ctx, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(i18n::t(lang, "profiles.switcher_subtitle"))
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                        )
                        .wrap(),
                    );
                    ui.add_space(10.0);

                    let active_id = self.profile_store.active_id.clone();
                    let profiles = self.profile_store.profiles.clone();

                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            for p in &profiles {
                                let is_active = p.id == active_id;
                                egui::Frame::none()
                                    .fill(if is_active { ACCENT_TINT } else { BG_SURFACE })
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        if is_active { ACCENT_EDGE } else { BORDER_HAIRLINE },
                                    ))
                                    .rounding(egui::Rounding::same(3.0))
                                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let (av_rect, av_resp) = ui.allocate_exact_size(
                                                egui::vec2(32.0, 32.0),
                                                egui::Sense::click(),
                                            );
                                            draw_profile_avatar(
                                                ui.painter(),
                                                av_rect,
                                                p.bg_color32(),
                                                p.icon,
                                                p.icon_color32(),
                                                if is_active { ACCENT } else { BORDER_ACTIVE },
                                            );
                                            if av_resp
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                switch_target = Some(p.id.clone());
                                            }

                                            ui.add_space(4.0);
                                            let name_w = if is_active { 126.0 } else { 196.0 };
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(name_w, 28.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.set_max_width(name_w);
                                                    let name_resp = ui
                                                        .add(
                                                            egui::Label::new(
                                                                egui::RichText::new(&p.name)
                                                                    .size(13.5)
                                                                    .strong()
                                                                    .color(TEXT_PRIMARY),
                                                            )
                                                            .truncate()
                                                            .sense(egui::Sense::click()),
                                                        )
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    if name_resp.clicked() {
                                                        switch_target = Some(p.id.clone());
                                                    }
                                                },
                                            );

                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui
                                                        .small_button(i18n::t(lang, "profiles.edit"))
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .clicked()
                                                    {
                                                        start_edit = Some(p.clone());
                                                    }
                                                    if is_active {
                                                        status_badge(
                                                            ui,
                                                            ACCENT,
                                                            &i18n::t(lang, "profiles.active_badge"),
                                                        );
                                                    }
                                                },
                                            );
                                        });
                                    });
                                ui.add_space(6.0);
                            }
                        });

                    ui.add_space(4.0);
                    hairline_divider(ui);
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        let new_btn = egui::Button::new(
                            egui::RichText::new(i18n::t(lang, "profiles.new_profile"))
                                .size(12.5)
                                .strong()
                                .color(TEXT_PRIMARY),
                        )
                        .fill(ACCENT_TINT)
                        .stroke(egui::Stroke::new(1.0_f32, ACCENT_EDGE))
                        .rounding(egui::Rounding::same(3.0));
                        if ui
                            .add(new_btn)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            start_create = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(i18n::t(lang, "profiles.close"))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                switch_target = Some(active_id.clone());
                            }
                        });
                    });
                });

            self.profile_switcher_open = open;
            if let Some(target) = switch_target {
                if target != self.profile_store.active_id {
                    self.switch_profile(&target);
                }
                self.profile_switcher_open = false;
            }
            if let Some(meta) = start_edit {
                self.profile_editor = Some(ProfileEditorDraft {
                    editing_id: Some(meta.id),
                    name: meta.name,
                    icon: meta.icon,
                    bg_color: meta.bg_color,
                    icon_color: meta.icon_color,
                    clone_current: false,
                    error: None,
                });
            } else if start_create {
                let idx = self.profile_store.profiles.len() % BG_SWATCHES.len();
                self.profile_editor = Some(ProfileEditorDraft {
                    editing_id: None,
                    name: String::new(),
                    icon: ProfileIcon::ALL[self.profile_store.profiles.len() % ProfileIcon::ALL.len()],
                    bg_color: BG_SWATCHES[idx],
                    icon_color: ICON_SWATCHES[idx],
                    clone_current: true,
                    error: None,
                });
            }
        }

        // 2. Create / Edit Profile Modal (Name + 16 Icons + Background & Icon Colors)
        if let Some(mut draft) = self.profile_editor.clone() {
            let is_edit = draft.editing_id.is_some();
            let title = if is_edit {
                i18n::t(lang, "profiles.edit_title")
            } else {
                i18n::t(lang, "profiles.create_title")
            };
            let mut keep_open = true;
            let mut save_clicked = false;
            let mut cancel_clicked = false;
            let mut delete_clicked = false;
            let can_delete = is_edit && self.profile_store.profiles.len() > 1;

            egui::Window::new(title)
                .open(&mut keep_open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .min_width(430.0)
                .max_width(430.0)
                .frame(
                    egui::Frame::window(&ctx.style())
                        .fill(BG_CHROME)
                        .stroke(egui::Stroke::new(1.0_f32, BORDER_ACTIVE))
                        .rounding(egui::Rounding::same(4.0))
                        .inner_margin(egui::Margin::same(16.0)),
                )
                .show(ctx, |ui| {
                    // Live avatar preview + Name input
                    ui.horizontal(|ui| {
                        let (av_rect, _) =
                            ui.allocate_exact_size(egui::vec2(56.0, 56.0), egui::Sense::hover());
                        let bg = egui::Color32::from_rgb(
                            draft.bg_color[0],
                            draft.bg_color[1],
                            draft.bg_color[2],
                        );
                        let fg = egui::Color32::from_rgb(
                            draft.icon_color[0],
                            draft.icon_color[1],
                            draft.icon_color[2],
                        );
                        draw_profile_avatar(ui.painter(), av_rect, bg, draft.icon, fg, BORDER_ACTIVE);

                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(i18n::t(lang, "profiles.name_label"))
                                    .size(12.0)
                                    .color(TEXT_SECONDARY),
                            );
                            let name_edit = ui.add(
                                egui::TextEdit::singleline(&mut draft.name)
                                    .desired_width(310.0)
                                    .hint_text(i18n::t(lang, "profiles.name_hint")),
                            );
                            if name_edit.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                save_clicked = true;
                            }
                        });
                    });

                    if !is_edit {
                        ui.add_space(10.0);
                        setting_toggle_row(
                            ui,
                            &i18n::t(lang, "profiles.clone_current"),
                            &i18n::t(lang, "profiles.clone_current_desc"),
                            &mut draft.clone_current,
                        );
                    }

                    ui.add_space(12.0);
                    hairline_divider(ui);
                    ui.add_space(10.0);

                    // 16 Unique Icons Grid (8x2)
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "profiles.icon_label"))
                            .size(12.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    let cur_bg = egui::Color32::from_rgb(
                        draft.bg_color[0],
                        draft.bg_color[1],
                        draft.bg_color[2],
                    );
                    let cur_fg = egui::Color32::from_rgb(
                        draft.icon_color[0],
                        draft.icon_color[1],
                        draft.icon_color[2],
                    );
                    for row in ProfileIcon::ALL.chunks(8) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                            for &icon in row {
                                let selected = draft.icon == icon;
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(42.0, 42.0),
                                    egui::Sense::click(),
                                );
                                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                if resp.clicked() {
                                    draft.icon = icon;
                                }
                                draw_profile_avatar(
                                    ui.painter(),
                                    rect,
                                    if selected { cur_bg } else { BG_SURFACE },
                                    icon,
                                    if selected { cur_fg } else { TEXT_SECONDARY },
                                    if selected {
                                        ACCENT
                                    } else if resp.hovered() {
                                        BORDER_ACTIVE
                                    } else {
                                        BORDER_HAIRLINE
                                    },
                                );
                            }
                        });
                    }

                    ui.add_space(12.0);

                    // Background Color Swatches + Custom Color Picker
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "profiles.bg_color_label"))
                            .size(12.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for swatch in BG_SWATCHES {
                            let selected = draft.bg_color == swatch;
                            let (r, resp) =
                                ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                draft.bg_color = swatch;
                            }
                            ui.painter().rect(
                                r,
                                egui::Rounding::same(3.0),
                                egui::Color32::from_rgb(swatch[0], swatch[1], swatch[2]),
                                egui::Stroke::new(
                                    if selected { 2.0_f32 } else { 1.0_f32 },
                                    if selected { ACCENT } else { BORDER_ACTIVE },
                                ),
                            );
                        }
                        ui.add_space(4.0);
                        ui.color_edit_button_srgb(&mut draft.bg_color);
                    });

                    ui.add_space(10.0);

                    // Icon Color Swatches + Custom Color Picker
                    ui.label(
                        egui::RichText::new(i18n::t(lang, "profiles.icon_color_label"))
                            .size(12.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for swatch in ICON_SWATCHES {
                            let selected = draft.icon_color == swatch;
                            let (r, resp) =
                                ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                draft.icon_color = swatch;
                            }
                            ui.painter().rect(
                                r,
                                egui::Rounding::same(3.0),
                                egui::Color32::from_rgb(swatch[0], swatch[1], swatch[2]),
                                egui::Stroke::new(
                                    if selected { 2.0_f32 } else { 1.0_f32 },
                                    if selected { ACCENT } else { BORDER_ACTIVE },
                                ),
                            );
                        }
                        ui.add_space(4.0);
                        ui.color_edit_button_srgb(&mut draft.icon_color);
                    });

                    if let Some(err) = &draft.error {
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(err)
                                .size(11.5)
                                .color(STATUS_RED),
                        );
                    }

                    ui.add_space(14.0);
                    hairline_divider(ui);
                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        if can_delete
                            && ui
                                .button(
                                    egui::RichText::new(i18n::t(lang, "profiles.delete"))
                                        .color(STATUS_RED),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                        {
                            delete_clicked = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let save_btn = egui::Button::new(
                                egui::RichText::new(i18n::t(lang, "profiles.save"))
                                    .size(12.5)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            )
                            .fill(ACCENT_TINT)
                            .stroke(egui::Stroke::new(1.0_f32, ACCENT))
                            .rounding(egui::Rounding::same(3.0));
                            if ui
                                .add(save_btn)
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                save_clicked = true;
                            }
                            if ui
                                .button(i18n::t(lang, "profiles.cancel"))
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                cancel_clicked = true;
                            }
                        });
                    });
                });

            if !keep_open || cancel_clicked {
                self.profile_editor = None;
            } else if delete_clicked {
                if let Some(id) = draft.editing_id.as_deref() {
                    match self.profile_store.delete_profile(id) {
                        Ok(Some(mut next_cfg)) => {
                            next_cfg.sanitize();
                            self.config = next_cfg;
                            self.selected_widget_id = None;
                            self.undo_stack.clear();
                            if let Some(t) = &self.tray {
                                t.set_language(self.config.general.language);
                            }
                            let _ = self.config_tx.send(self.config.clone());
                            self.profile_editor = None;
                        }
                        Ok(None) => {
                            self.profile_editor = None;
                        }
                        Err(err) => {
                            draft.error = Some(err.to_string());
                            self.profile_editor = Some(draft);
                        }
                    }
                }
            } else if save_clicked {
                if draft.name.trim().is_empty() {
                    draft.error = Some(i18n::t(lang, "profiles.name_required"));
                    self.profile_editor = Some(draft);
                } else if let Some(id) = draft.editing_id.as_deref() {
                    match self.profile_store.update_profile(
                        id,
                        draft.name.clone(),
                        draft.icon,
                        draft.bg_color,
                        draft.icon_color,
                    ) {
                        Ok(()) => self.profile_editor = None,
                        Err(err) => {
                            draft.error = Some(err.to_string());
                            self.profile_editor = Some(draft);
                        }
                    }
                } else {
                    let seed = if draft.clone_current {
                        self.config.clone()
                    } else {
                        let mut fresh = AppConfig::default();
                        fresh.general.language = self.config.general.language;
                        fresh
                    };
                    match self.profile_store.create_profile(
                        draft.name.clone(),
                        draft.icon,
                        draft.bg_color,
                        draft.icon_color,
                        &seed,
                    ) {
                        Ok(created) => {
                            self.profile_editor = None;
                            self.profile_switcher_open = false;
                            self.switch_profile(&created.id);
                        }
                        Err(err) => {
                            draft.error = Some(err.to_string());
                            self.profile_editor = Some(draft);
                        }
                    }
                }
            } else {
                self.profile_editor = Some(draft);
            }
        }
    }

    fn render_monitor_viewport(&mut self, ctx: &egui::Context) {
        if self.config.device.model != DisplayModel::MonitorWindow
            || !self.config.device.monitor_window_open
        {
            return;
        }
        let (cw, ch) = self.config.device.canvas_size();
        let fullscreen = self.config.device.monitor_fullscreen;
        let always_on_top = self.config.device.monitor_always_on_top;
        let pos = self.config.device.monitor_pos;
        let tex_id = self.preview_tex.as_ref().map(|t| (t.id(), t.size_vec2()));
        let mut close_requested = false;
        let mut toggle_fullscreen = false;

        let mut builder = egui::ViewportBuilder::default()
            .with_title("MiraLite Display")
            .with_decorations(false)
            .with_inner_size([cw as f32, ch as f32])
            .with_position([pos[0], pos[1]])
            .with_fullscreen(fullscreen);
        if always_on_top {
            builder = builder.with_always_on_top();
        }

        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("miralite_hdmi_display"),
            builder,
            |vctx, _class| {
                vctx.request_repaint_after(Duration::from_millis(120));
                if vctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
                    close_requested = true;
                }
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().fill(egui::Color32::BLACK))
                    .show(vctx, |ui| {
                        let rect = ui.max_rect();
                        let resp = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                        if resp.drag_started() && !fullscreen {
                            vctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        if resp.double_clicked() {
                            toggle_fullscreen = true;
                        }
                        if let Some((tid, tsz)) = tex_id {
                            let aspect = (tsz.x / tsz.y.max(1.0)).max(0.1);
                            let avail_aspect = (rect.width() / rect.height().max(1.0)).max(0.1);
                            let (dw, dh) = if avail_aspect > aspect {
                                (rect.height() * aspect, rect.height())
                            } else {
                                (rect.width(), rect.width() / aspect)
                            };
                            let draw_rect = egui::Rect::from_center_size(
                                rect.center(),
                                egui::vec2(dw, dh),
                            );
                            ui.painter().image(
                                tid,
                                draw_rect,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                egui::Color32::WHITE,
                            );
                        }
                        if resp.hovered() {
                            let pill = egui::Rect::from_min_size(
                                egui::pos2(rect.right() - 280.0, rect.bottom() - 32.0),
                                egui::vec2(268.0, 22.0),
                            );
                            ui.painter().rect(
                                pill,
                                egui::Rounding::same(11.0),
                                egui::Color32::from_rgba_unmultiplied(10, 12, 14, 190),
                                egui::Stroke::new(1.0_f32, BORDER_ACTIVE),
                            );
                            ui.painter().text(
                                pill.center(),
                                egui::Align2::CENTER_CENTER,
                                "Drag to move · Double-click fullscreen · Esc close",
                                egui::FontId::proportional(11.0),
                                TEXT_SECONDARY,
                            );
                        }
                    });
            },
        );

        if close_requested {
            self.config.device.monitor_window_open = false;
            self.push_config(true);
        } else if toggle_fullscreen {
            self.config.device.monitor_fullscreen = !self.config.device.monitor_fullscreen;
            self.push_config(true);
        }
    }
}

fn inner_grid_rect(preview_rect: egui::Rect, cw: u32, ch: u32) -> egui::Rect {
    let dpi = ((cw.max(ch) as f32 / 1280.0).min(cw.min(ch) as f32 / 720.0)).clamp(1.0, 3.0);
    let m = if cw <= 600 || ch <= 360 { 4.0 } else { 10.0 * dpi };
    let mx = preview_rect.width() * (m / cw.max(1) as f32);
    let my = preview_rect.height() * (m / ch.max(1) as f32);
    egui::Rect::from_min_max(
        preview_rect.min + egui::vec2(mx, my),
        preview_rect.max - egui::vec2(mx, my),
    )
}

fn cell_to_screen(grid_rect: egui::Rect, ori: Orientation, cell: (u8, u8, u8, u8)) -> egui::Rect {
    let (cols, rows) = editor::grid_dims(ori);
    let cw = grid_rect.width() / cols as f32;
    let ch = grid_rect.height() / rows as f32;
    let (x, y, w, h) = cell;
    egui::Rect::from_min_size(
        egui::pos2(
            grid_rect.left() + x as f32 * cw,
            grid_rect.top() + y as f32 * ch,
        ),
        egui::vec2(w as f32 * cw, h as f32 * ch),
    )
}

fn hit_test_resize_handle(wr: egui::Rect, pos: egui::Pos2) -> Option<ResizeEdge> {
    let se = egui::Rect::from_center_size(wr.right_bottom(), egui::vec2(18.0, 18.0));
    if se.contains(pos) {
        return Some(ResizeEdge::SouthEast);
    }
    let e = egui::Rect::from_center_size(egui::pos2(wr.right(), wr.center().y), egui::vec2(14.0, 26.0));
    if e.contains(pos) {
        return Some(ResizeEdge::East);
    }
    let s = egui::Rect::from_center_size(egui::pos2(wr.center().x, wr.bottom()), egui::vec2(26.0, 14.0));
    if s.contains(pos) {
        return Some(ResizeEdge::South);
    }
    let w = egui::Rect::from_center_size(egui::pos2(wr.left(), wr.center().y), egui::vec2(14.0, 26.0));
    if w.contains(pos) {
        return Some(ResizeEdge::West);
    }
    let n = egui::Rect::from_center_size(egui::pos2(wr.center().x, wr.top()), egui::vec2(26.0, 14.0));
    if n.contains(pos) {
        return Some(ResizeEdge::North);
    }
    None
}

fn resize_cursor(edge: ResizeEdge) -> egui::CursorIcon {
    match edge {
        ResizeEdge::East | ResizeEdge::West => egui::CursorIcon::ResizeHorizontal,
        ResizeEdge::North | ResizeEdge::South => egui::CursorIcon::ResizeVertical,
        ResizeEdge::SouthEast => egui::CursorIcon::ResizeNwSe,
    }
}

fn draw_resize_handles(painter: &egui::Painter, wr: egui::Rect) {
    // Corner SE handle (primary scale grip)
    painter.rect_filled(
        egui::Rect::from_center_size(wr.right_bottom(), egui::vec2(9.0, 9.0)),
        1.0,
        ACCENT,
    );
    // Edge grips (E, S, W, N)
    painter.rect_filled(
        egui::Rect::from_center_size(egui::pos2(wr.right(), wr.center().y), egui::vec2(5.0, 18.0)),
        1.0,
        ACCENT,
    );
    painter.rect_filled(
        egui::Rect::from_center_size(egui::pos2(wr.center().x, wr.bottom()), egui::vec2(18.0, 5.0)),
        1.0,
        ACCENT,
    );
    painter.rect_filled(
        egui::Rect::from_center_size(egui::pos2(wr.left(), wr.center().y), egui::vec2(5.0, 18.0)),
        1.0,
        ACCENT_EDGE,
    );
    painter.rect_filled(
        egui::Rect::from_center_size(egui::pos2(wr.center().x, wr.top()), egui::vec2(18.0, 5.0)),
        1.0,
        ACCENT_EDGE,
    );
}

/// Authored Tech Noir miniature preview for each widget inside the right Widget Library.
fn draw_widget_mini_preview(p: &egui::Painter, r: egui::Rect, kind: WidgetKind) {
    p.rect(
        r,
        egui::Rounding::same(2.0),
        egui::Color32::from_rgb(7, 8, 10),
        egui::Stroke::new(1.0_f32, BORDER_HAIRLINE),
    );
    match kind {
        WidgetKind::Clock => {
            p.text(
                egui::pos2(r.left() + 10.0, r.center().y - 3.0),
                egui::Align2::LEFT_CENTER,
                "22:45",
                egui::FontId::monospace(20.0),
                TEXT_PRIMARY,
            );
            p.text(
                egui::pos2(r.left() + 78.0, r.center().y - 1.0),
                egui::Align2::LEFT_CENTER,
                ":08",
                egui::FontId::monospace(11.0),
                ACCENT,
            );
            p.text(
                egui::pos2(r.left() + 10.0, r.bottom() - 9.0),
                egui::Align2::LEFT_CENTER,
                "2026-12-26",
                egui::FontId::proportional(9.5),
                TEXT_MUTED,
            );
        }
        WidgetKind::Weather => {
            p.text(
                egui::pos2(r.left() + 10.0, r.center().y),
                egui::Align2::LEFT_CENTER,
                "14.5°",
                egui::FontId::monospace(20.0),
                TEXT_PRIMARY,
            );
            p.text(
                egui::pos2(r.right() - 10.0, r.top() + 15.0),
                egui::Align2::RIGHT_CENTER,
                "CLEAR",
                egui::FontId::proportional(10.5),
                ACCENT,
            );
            p.text(
                egui::pos2(r.right() - 10.0, r.bottom() - 11.0),
                egui::Align2::RIGHT_CENTER,
                "RH 62% • 11 km/h",
                egui::FontId::monospace(9.0),
                TEXT_MUTED,
            );
        }
        WidgetKind::Sysmon => {
            for (row, (lbl, lit)) in [("CPU", 9), ("GPU", 5), ("RAM", 10)].into_iter().enumerate() {
                let y = r.top() + 12.0 + row as f32 * 13.0;
                p.text(
                    egui::pos2(r.left() + 10.0, y),
                    egui::Align2::LEFT_CENTER,
                    lbl,
                    egui::FontId::monospace(9.0),
                    TEXT_MUTED,
                );
                for s in 0..14 {
                    let sx = r.left() + 42.0 + s as f32 * 9.5;
                    let col = if s < lit {
                        ACCENT
                    } else {
                        egui::Color32::from_rgb(24, 28, 35)
                    };
                    p.rect_filled(
                        egui::Rect::from_min_size(egui::pos2(sx, y - 3.0), egui::vec2(7.0, 6.0)),
                        0.0,
                        col,
                    );
                }
            }
        }
        WidgetKind::Media => {
            let cy = r.center().y;
            let tri = vec![
                egui::pos2(r.left() + 12.0, cy - 6.0),
                egui::pos2(r.left() + 22.0, cy),
                egui::pos2(r.left() + 12.0, cy + 6.0),
            ];
            p.add(egui::Shape::convex_polygon(tri, ACCENT, egui::Stroke::NONE));
            p.text(
                egui::pos2(r.left() + 32.0, cy - 5.0),
                egui::Align2::LEFT_CENTER,
                "Midnight City",
                egui::FontId::proportional(11.5),
                TEXT_PRIMARY,
            );
            p.text(
                egui::pos2(r.left() + 32.0, cy + 8.0),
                egui::Align2::LEFT_CENTER,
                "M83",
                egui::FontId::proportional(9.5),
                TEXT_MUTED,
            );
        }
        WidgetKind::Image => {
            let fr = egui::Rect::from_min_max(
                r.min + egui::vec2(10.0, 9.0),
                egui::pos2(r.left() + 58.0, r.bottom() - 9.0),
            );
            p.rect_stroke(fr, 1.0, egui::Stroke::new(1.0_f32, BORDER_ACTIVE));
            let s = egui::Stroke::new(1.3_f32, ACCENT);
            p.line_segment([egui::pos2(fr.left() + 4.0, fr.bottom() - 4.0), egui::pos2(fr.left() + 17.0, fr.top() + 11.0)], s);
            p.line_segment([egui::pos2(fr.left() + 17.0, fr.top() + 11.0), egui::pos2(fr.left() + 28.0, fr.bottom() - 10.0)], s);
            p.line_segment([egui::pos2(fr.left() + 28.0, fr.bottom() - 10.0), egui::pos2(fr.left() + 37.0, fr.top() + 15.0)], s);
            p.line_segment([egui::pos2(fr.left() + 37.0, fr.top() + 15.0), egui::pos2(fr.right() - 4.0, fr.bottom() - 4.0)], s);
            p.text(
                egui::pos2(fr.right() + 12.0, r.center().y - 5.0),
                egui::Align2::LEFT_CENTER,
                "PNG / JPG / GIF",
                egui::FontId::monospace(10.5),
                TEXT_PRIMARY,
            );
            p.text(
                egui::pos2(fr.right() + 12.0, r.center().y + 9.0),
                egui::Align2::LEFT_CENTER,
                "Cover • Contain",
                egui::FontId::proportional(9.5),
                TEXT_MUTED,
            );
        }
        WidgetKind::BambuLab => {
            p.text(
                egui::pos2(r.left() + 10.0, r.top() + 14.0),
                egui::Align2::LEFT_CENTER,
                "PRINTING",
                egui::FontId::proportional(10.5),
                ACCENT,
            );
            p.text(
                egui::pos2(r.right() - 10.0, r.top() + 14.0),
                egui::Align2::RIGHT_CENTER,
                "68%",
                egui::FontId::monospace(12.5),
                TEXT_PRIMARY,
            );
            for s in 0..18 {
                let sx = r.left() + 10.0 + s as f32 * 10.5;
                let col = if s < 12 {
                    ACCENT
                } else {
                    egui::Color32::from_rgb(24, 28, 35)
                };
                p.rect_filled(
                    egui::Rect::from_min_size(egui::pos2(sx, r.top() + 25.0), egui::vec2(8.0, 7.0)),
                    0.0,
                    col,
                );
            }
            p.text(
                egui::pos2(r.left() + 10.0, r.bottom() - 8.0),
                egui::Align2::LEFT_CENTER,
                "220°C / 55°C • AMS #2",
                egui::FontId::monospace(9.0),
                TEXT_MUTED,
            );
        }
        WidgetKind::Wow => {
            p.text(
                egui::pos2(r.left() + 10.0, r.top() + 18.0),
                egui::Align2::LEFT_CENTER,
                "1.482g 54s",
                egui::FontId::monospace(14.0),
                STATUS_AMBER,
            );
            p.text(
                egui::pos2(r.right() - 10.0, r.top() + 14.0),
                egui::Align2::RIGHT_CENTER,
                "LIVE",
                egui::FontId::monospace(9.5),
                ACCENT,
            );
            p.text(
                egui::pos2(r.left() + 10.0, r.bottom() - 10.0),
                egui::Align2::LEFT_CENTER,
                "Bags 18/76 • 91%",
                egui::FontId::monospace(9.5),
                TEXT_MUTED,
            );
        }
    }
}

fn grid_stepper_row(
    ui: &mut egui::Ui,
    label: &str,
    value: u8,
    min: u8,
    max: u8,
) -> Option<u8> {
    let mut next = None;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(12.0).color(TEXT_SECONDARY));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let can_inc = value < max;
            if ui
                .add_enabled(can_inc, egui::Button::new("+").min_size(egui::vec2(26.0, 22.0)))
                .clicked()
            {
                next = Some(value + 1);
            }
            ui.label(
                egui::RichText::new(format!("{value:2}"))
                    .size(12.0)
                    .monospace()
                    .color(TEXT_PRIMARY),
            );
            let can_dec = value > min;
            if ui
                .add_enabled(can_dec, egui::Button::new("−").min_size(egui::vec2(26.0, 22.0)))
                .clicked()
            {
                next = Some(value - 1);
            }
        });
    });
    next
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
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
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
        NavIcon::Library => {
            for (dx, dy) in [(-3.2, -3.2), (3.2, -3.2), (-3.2, 3.2), (3.2, 3.2)] {
                let r = egui::Rect::from_center_size(c + egui::vec2(dx, dy), egui::vec2(4.4, 4.4));
                painter.rect_stroke(r, 0.5, s);
            }
        }
        NavIcon::Themes => {
            // Precision color-swatch / palette emblem
            let card = egui::Rect::from_center_size(c, egui::vec2(12.0, 11.0));
            painter.rect_stroke(card, 2.0, s);
            painter.circle_filled(c + egui::vec2(-2.8, -1.8), 1.4, color);
            painter.circle_filled(c + egui::vec2(2.8, -1.8), 1.4, color);
            painter.line_segment(
                [c + egui::vec2(-3.6, 2.4), c + egui::vec2(3.6, 2.4)],
                s,
            );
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
    let fg = if selected || response.hovered() {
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

fn sidebar_profile_button(
    ui: &mut egui::Ui,
    profile: &ProfileMeta,
    open: bool,
    sub_label: &str,
) -> bool {
    let desired = egui::vec2(ui.available_width(), 44.0);
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);

    let bg = if open {
        ACCENT_TINT
    } else if response.hovered() {
        BG_ELEVATED
    } else {
        BG_SURFACE
    };
    let border = if open {
        ACCENT_EDGE
    } else if response.hovered() {
        BORDER_ACTIVE
    } else {
        BORDER_HAIRLINE
    };

    let p = ui.painter();
    p.rect(
        rect,
        egui::Rounding::same(4.0),
        bg,
        egui::Stroke::new(1.0_f32, border),
    );

    let av_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 7.0, rect.center().y - 15.0),
        egui::vec2(30.0, 30.0),
    );
    draw_profile_avatar(
        p,
        av_rect,
        profile.bg_color32(),
        profile.icon,
        profile.icon_color32(),
        if open { ACCENT } else { BORDER_ACTIVE },
    );

    // Profile name + subtle label
    let text_x = av_rect.right() + 9.0;
    let display_name: String = if profile.name.chars().count() > 13 {
        let mut s: String = profile.name.chars().take(12).collect();
        s.push('…');
        s
    } else {
        profile.name.clone()
    };
    p.text(
        egui::pos2(text_x, rect.center().y - 6.0),
        egui::Align2::LEFT_CENTER,
        display_name,
        egui::FontId::proportional(12.5),
        TEXT_PRIMARY,
    );
    p.text(
        egui::pos2(text_x, rect.center().y + 8.0),
        egui::Align2::LEFT_CENTER,
        sub_label,
        egui::FontId::monospace(9.5),
        TEXT_MUTED,
    );

    // Subtle up/down chevron on right
    let cx = rect.right() - 12.0;
    let cy = rect.center().y;
    let chev = egui::Stroke::new(1.2_f32, if open { ACCENT } else { TEXT_MUTED });
    p.line_segment([egui::pos2(cx - 3.0, cy - 2.0), egui::pos2(cx, cy - 5.0)], chev);
    p.line_segment([egui::pos2(cx + 3.0, cy - 2.0), egui::pos2(cx, cy - 5.0)], chev);
    p.line_segment([egui::pos2(cx - 3.0, cy + 2.0), egui::pos2(cx, cy + 5.0)], chev);
    p.line_segment([egui::pos2(cx + 3.0, cy + 2.0), egui::pos2(cx, cy + 5.0)], chev);

    response.clicked()
}

fn setting_toggle_row(ui: &mut egui::Ui, title: &str, subtitle: &str, value: &mut bool) -> bool {
    let mut changed = false;
    let text_w = (ui.available_width() - 54.0).max(110.0);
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

fn draw_plugin_icon(
    ui: &mut egui::Ui,
    tex: Option<&egui::TextureHandle>,
    size: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    p.rect_filled(rect, egui::Rounding::same(6.0), BG_INPUT);
    if let Some(t) = tex {
        p.image(
            t.id(),
            rect.shrink(1.0),
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    } else {
        let inner = rect.shrink(size * 0.28);
        p.rect_stroke(
            inner,
            egui::Rounding::same(2.0),
            egui::Stroke::new(1.2_f32, BORDER_ACTIVE),
        );
    }
    p.rect_stroke(
        rect,
        egui::Rounding::same(6.0),
        egui::Stroke::new(
            1.0_f32,
            if resp.hovered() {
                ACCENT_EDGE
            } else {
                BORDER_HAIRLINE
            },
        ),
    );
    resp
}

fn draw_theme_mini_preview(p: &egui::Painter, rect: egui::Rect, style: &ThemeStyle) {
    let void_c = egui::Color32::from_rgb(style.void_bg[0], style.void_bg[1], style.void_bg[2]);
    let panel_c = egui::Color32::from_rgb(style.panel_bg[0], style.panel_bg[1], style.panel_bg[2]);
    let grid_c = egui::Color32::from_rgb(style.grid_line[0], style.grid_line[1], style.grid_line[2]);
    let txt_c = egui::Color32::from_rgb(
        style.text_primary[0],
        style.text_primary[1],
        style.text_primary[2],
    );
    let acc_c = egui::Color32::from_rgb(style.accent[0], style.accent[1], style.accent[2]);
    let off_c = egui::Color32::from_rgb(style.seg_off[0], style.seg_off[1], style.seg_off[2]);

    p.rect_filled(rect, egui::Rounding::same(3.0), void_c);
    let inner = rect.shrink(6.0);
    let gap = (style.cell_gap * 0.6).clamp(0.0, 5.0);
    let rad = egui::Rounding::same((style.corner_radius * 0.5).clamp(0.0, 6.0));
    let half_w = (inner.width() - gap) * 0.5;

    let left_box = egui::Rect::from_min_size(inner.min, egui::vec2(half_w, inner.height()));
    let right_box = egui::Rect::from_min_size(
        egui::pos2(inner.left() + half_w + gap, inner.top()),
        egui::vec2(half_w, inner.height()),
    );

    for b in [left_box, right_box] {
        p.rect(b, rad, panel_c, egui::Stroke::new(1.0_f32, grid_c));
        if style.frame_style == FrameStyle::BrutalistRule {
            p.rect_filled(
                egui::Rect::from_min_size(b.min, egui::vec2(b.width(), 2.5)),
                0.0,
                egui::Color32::from_rgb(style.tick_mark[0], style.tick_mark[1], style.tick_mark[2]),
            );
        }
    }

    p.text(
        left_box.center() + egui::vec2(-8.0, 0.0),
        egui::Align2::CENTER_CENTER,
        "14:28",
        egui::FontId::monospace((inner.height() * 0.28).clamp(16.0, 26.0)),
        txt_c,
    );
    p.text(
        left_box.center() + egui::vec2(38.0, 2.0),
        egui::Align2::LEFT_CENTER,
        ":05",
        egui::FontId::monospace(11.0),
        acc_c,
    );

    for (idx, frac) in [(0, 0.72_f32), (1, 0.45), (2, 0.60)] {
        let by = right_box.top() + 18.0 + idx as f32 * ((right_box.height() - 32.0) / 3.0);
        let bar_r = egui::Rect::from_min_size(
            egui::pos2(right_box.left() + 12.0, by),
            egui::vec2((right_box.width() - 24.0).max(20.0), 8.0),
        );
        p.rect_filled(bar_r, egui::Rounding::same(1.5), off_c);
        p.rect_filled(
            egui::Rect::from_min_size(bar_r.min, egui::vec2(bar_r.width() * frac, bar_r.height())),
            egui::Rounding::same(1.5),
            acc_c,
        );
    }
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    ((a as f32) + ((b as f32) - (a as f32)) * t.clamp(0.0, 1.0)).round() as u8
}
