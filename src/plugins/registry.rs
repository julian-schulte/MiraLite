use crate::config::{AppConfig, WidgetKind};
use crate::i18n::Language;
use anyhow::{anyhow, bail, Context, Result};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::Duration;

pub const DEFAULT_REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/julian-schulte/MiraLite-Plugins/main/registry.json";
pub const DEFAULT_RAW_BASE_URL: &str =
    "https://raw.githubusercontent.com/julian-schulte/MiraLite-Plugins/main/";

const MAX_REGISTRY_BYTES: usize = 2 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_PLUGIN_FILE_BYTES: usize = 10 * 1024 * 1024;

pub fn is_allowed_remote_url(url: &str) -> bool {
    url.starts_with(DEFAULT_RAW_BASE_URL) && !url.contains("..")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginRegistry {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub repository: String,
    #[serde(default = "default_raw_base_url")]
    pub raw_base_url: String,
    #[serde(default)]
    pub plugins: Vec<PluginEntry>,
}

fn default_schema_version() -> u32 {
    1
}

fn default_raw_base_url() -> String {
    DEFAULT_RAW_BASE_URL.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PluginLocaleOverride {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub short_description: Option<String>,
    #[serde(default)]
    pub full_description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginScreenshot {
    pub path: String,
    #[serde(default)]
    pub caption: String,
    #[serde(default)]
    pub caption_de: Option<String>,
}

impl PluginScreenshot {
    pub fn caption_for(&self, lang: Language) -> &str {
        if lang == Language::De {
            if let Some(de) = self.caption_de.as_deref() {
                if !de.trim().is_empty() {
                    return de;
                }
            }
        }
        &self.caption
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginFile {
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub builtin_widget_kind: Option<String>,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub short_description: String,
    #[serde(default)]
    pub full_description: String,
    #[serde(default)]
    pub i18n: HashMap<String, PluginLocaleOverride>,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub screenshots: Vec<PluginScreenshot>,
    #[serde(default)]
    pub files: Vec<PluginFile>,
    #[serde(default)]
    pub homepage: String,
}

impl PluginEntry {
    pub fn display_name(&self, lang: Language) -> &str {
        if lang == Language::De {
            if let Some(n) = self.i18n.get("de").and_then(|o| o.name.as_deref()) {
                if !n.trim().is_empty() {
                    return n;
                }
            }
        }
        &self.name
    }

    pub fn short_desc(&self, lang: Language) -> &str {
        if lang == Language::De {
            if let Some(s) = self
                .i18n
                .get("de")
                .and_then(|o| o.short_description.as_deref())
            {
                if !s.trim().is_empty() {
                    return s;
                }
            }
        }
        &self.short_description
    }

    pub fn full_desc(&self, lang: Language) -> &str {
        if lang == Language::De {
            if let Some(s) = self
                .i18n
                .get("de")
                .and_then(|o| o.full_description.as_deref())
            {
                if !s.trim().is_empty() {
                    return s;
                }
            }
        }
        &self.full_description
    }

    pub fn widget_kind(&self) -> Option<WidgetKind> {
        match self.builtin_widget_kind.as_deref() {
            Some("clock") => Some(WidgetKind::Clock),
            Some("weather") => Some(WidgetKind::Weather),
            Some("sysmon") => Some(WidgetKind::Sysmon),
            Some("media") => Some(WidgetKind::Media),
            Some("image") => Some(WidgetKind::Image),
            Some("bambulab") => Some(WidgetKind::BambuLab),
            Some("wow") => Some(WidgetKind::Wow),
            _ => None,
        }
    }

    pub fn matches_query(&self, query: &str, lang: Language) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let fields = [
            self.id.as_str(),
            self.name.as_str(),
            self.display_name(lang),
            self.author.as_str(),
            self.category.as_str(),
            self.short_description.as_str(),
            self.short_desc(lang),
            self.full_description.as_str(),
            self.full_desc(lang),
        ];
        if fields.iter().any(|f| f.to_lowercase().contains(&q)) {
            return true;
        }
        self.tags.iter().any(|t| t.to_lowercase().contains(&q))
    }

    pub fn resolve_asset_url(&self, raw_base: &str, rel_path: &str) -> String {
        let trimmed = rel_path.trim();
        if trimmed.is_empty() || trimmed.contains("..") || trimmed.contains('\\') {
            return String::new();
        }
        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            return if is_allowed_remote_url(trimmed) {
                trimmed.to_string()
            } else {
                String::new()
            };
        }
        let base = if is_allowed_remote_url(raw_base.trim()) {
            raw_base.trim()
        } else {
            DEFAULT_RAW_BASE_URL
        };
        format!(
            "{}/{}",
            base.trim_end_matches('/'),
            trimmed.trim_start_matches('/')
        )
    }

    pub fn is_installed(&self, cfg: &AppConfig) -> bool {
        cfg.is_plugin_installed(&self.id)
    }
}

pub fn plugins_root_dir() -> PathBuf {
    let cfg_path = AppConfig::config_path();
    cfg_path
        .parent()
        .map(|p| p.join("plugins"))
        .unwrap_or_else(|| PathBuf::from("plugins"))
}

pub fn plugin_install_dir(plugin_id: &str) -> Result<PathBuf> {
    validate_plugin_id(plugin_id)?;
    Ok(plugins_root_dir().join(plugin_id))
}

pub fn validate_plugin_id(id: &str) -> Result<()> {
    if id.is_empty() || id.len() > 64 {
        bail!("Invalid plugin id length");
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        bail!("Invalid characters in plugin id '{id}'");
    }
    Ok(())
}

pub fn validate_safe_rel_path(rel: &str) -> Result<PathBuf> {
    let trimmed = rel.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.contains('\\') {
        bail!("Invalid relative path '{rel}'");
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        bail!("Absolute path not allowed: '{rel}'");
    }
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("Unsafe path component in '{rel}'");
            }
        }
    }
    if clean.as_os_str().is_empty() {
        bail!("Empty normalized path '{rel}'");
    }
    Ok(clean)
}

pub fn scan_installed_plugins() -> HashSet<String> {
    let mut set = HashSet::new();
    let root = plugins_root_dir();
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("manifest.json").is_file() {
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    if validate_plugin_id(name).is_ok() {
                        set.insert(name.to_string());
                    }
                }
            }
        }
    }
    set
}

pub fn open_folder_in_os(path: &Path) -> Result<()> {
    if !path.exists() {
        fs::create_dir_all(path)?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .with_context(|| format!("Failed to open {}", path.display()))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .with_context(|| format!("Failed to open {}", path.display()))?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .with_context(|| format!("Failed to open {}", path.display()))?;
    }
    Ok(())
}

pub enum LibraryEvent {
    CatalogLoaded(Result<PluginRegistry, String>),
    ImageLoaded {
        url: String,
        result: Result<RgbaImage, String>,
    },
    InstallFinished {
        plugin_id: String,
        widget_kind: Option<WidgetKind>,
        result: Result<PathBuf, String>,
    },
}

pub struct PluginLibraryStore {
    rt: tokio::runtime::Handle,
    client: reqwest::Client,
    tx: mpsc::Sender<LibraryEvent>,
    rx: mpsc::Receiver<LibraryEvent>,
    pub registry: Option<Arc<PluginRegistry>>,
    pub loading_catalog: bool,
    pub catalog_error: Option<String>,
    pub installed_ids: HashSet<String>,
    pub installing_ids: HashSet<String>,
    pub status_notice: Option<(String, bool)>,
    requested_images: HashSet<String>,
    pub failed_images: HashSet<String>,
    pub loaded_images: HashMap<String, RgbaImage>,
}

impl PluginLibraryStore {
    pub fn new(rt: tokio::runtime::Handle) -> Self {
        let client = reqwest::Client::builder()
            .user_agent("MiraLite/0.1")
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let (tx, rx) = mpsc::channel();
        let installed_ids = scan_installed_plugins();
        let cached = load_cached_registry().map(Arc::new);

        let mut store = Self {
            rt,
            client,
            tx,
            rx,
            registry: cached,
            loading_catalog: false,
            catalog_error: None,
            installed_ids,
            installing_ids: HashSet::new(),
            status_notice: None,
            requested_images: HashSet::new(),
            failed_images: HashSet::new(),
            loaded_images: HashMap::new(),
        };
        store.refresh_catalog();
        store
    }

    pub fn refresh_catalog(&mut self) {
        if self.loading_catalog {
            return;
        }
        self.loading_catalog = true;
        self.catalog_error = None;
        self.installed_ids = scan_installed_plugins();
        let client = self.client.clone();
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = fetch_registry(&client, DEFAULT_REGISTRY_URL).await;
            if let Ok(ref reg) = res {
                let _ = save_cached_registry(reg);
            }
            let _ = tx.send(LibraryEvent::CatalogLoaded(
                res.map_err(|e| e.to_string()),
            ));
        });
    }

    pub fn ensure_image_requested(&mut self, url: &str) {
        if url.is_empty()
            || self.loaded_images.contains_key(url)
            || self.requested_images.contains(url)
        {
            return;
        }
        self.requested_images.insert(url.to_string());
        self.failed_images.remove(url);
        let client = self.client.clone();
        let tx = self.tx.clone();
        let url_owned = url.to_string();
        self.rt.spawn(async move {
            let res = fetch_image(&client, &url_owned).await;
            let _ = tx.send(LibraryEvent::ImageLoaded {
                url: url_owned,
                result: res.map_err(|e| e.to_string()),
            });
        });
    }

    pub fn install_plugin(&mut self, entry: PluginEntry, raw_base: String) {
        if self.installing_ids.contains(&entry.id) {
            return;
        }
        self.installing_ids.insert(entry.id.clone());
        let client = self.client.clone();
        let tx = self.tx.clone();
        let plugin_id = entry.id.clone();
        let widget_kind = entry.widget_kind();
        self.rt.spawn(async move {
            let res = download_and_install_plugin(&client, &entry, &raw_base).await;
            let _ = tx.send(LibraryEvent::InstallFinished {
                plugin_id,
                widget_kind,
                result: res.map_err(|e| e.to_string()),
            });
        });
    }

    pub fn uninstall_plugin(&mut self, plugin_id: &str) -> Result<()> {
        let dir = plugin_install_dir(plugin_id)?;
        if dir.exists() {
            fs::remove_dir_all(&dir)
                .with_context(|| format!("Failed to remove {}", dir.display()))?;
        }
        self.installed_ids.remove(plugin_id);
        Ok(())
    }

    /// Drains pending background results. Returns a list of `(plugin_id, Option<WidgetKind>)`
    /// for newly completed installations so the UI can activate them in `AppConfig`.
    pub fn poll_events(&mut self) -> Vec<(String, Option<WidgetKind>)> {
        let mut newly_installed = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                LibraryEvent::CatalogLoaded(res) => {
                    self.loading_catalog = false;
                    match res {
                        Ok(reg) => {
                            self.registry = Some(Arc::new(reg));
                            self.catalog_error = None;
                        }
                        Err(err) => {
                            self.catalog_error = Some(err);
                        }
                    }
                }
                LibraryEvent::ImageLoaded { url, result } => match result {
                    Ok(img) => {
                        self.loaded_images.insert(url, img);
                    }
                    Err(_) => {
                        self.failed_images.insert(url);
                    }
                },
                LibraryEvent::InstallFinished {
                    plugin_id,
                    widget_kind,
                    result,
                } => {
                    self.installing_ids.remove(&plugin_id);
                    match result {
                        Ok(_) => {
                            self.installed_ids.insert(plugin_id.clone());
                            newly_installed.push((plugin_id, widget_kind));
                        }
                        Err(err) => {
                            self.status_notice = Some((err, false));
                        }
                    }
                }
            }
        }
        newly_installed
    }
}

fn cache_file_path() -> PathBuf {
    plugins_root_dir().join("registry_cache.json")
}

fn load_cached_registry() -> Option<PluginRegistry> {
    let content = fs::read_to_string(cache_file_path()).ok()?;
    serde_json::from_str(&content).ok()
}

fn save_cached_registry(reg: &PluginRegistry) -> Result<()> {
    let path = cache_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(reg)?;
    fs::write(path, json)?;
    Ok(())
}

async fn fetch_bounded_bytes(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    if !is_allowed_remote_url(url) {
        bail!("Blocked untrusted URL: {url}");
    }
    let resp = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("Failed to fetch {url}"))?;
    if !resp.status().is_success() {
        bail!("HTTP {} fetching {url}", resp.status());
    }
    if let Some(len) = resp.content_length() {
        if len as usize > max_bytes {
            bail!("Response too large ({len} bytes > {max_bytes})");
        }
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > max_bytes {
        bail!("Response exceeded size limit ({} > {max_bytes})", bytes.len());
    }
    Ok(bytes.to_vec())
}

async fn fetch_registry(client: &reqwest::Client, url: &str) -> Result<PluginRegistry> {
    let bytes = fetch_bounded_bytes(client, url, MAX_REGISTRY_BYTES).await?;
    let reg: PluginRegistry =
        serde_json::from_slice(&bytes).context("Failed to parse plugin registry JSON")?;
    Ok(reg)
}

async fn fetch_image(client: &reqwest::Client, url: &str) -> Result<RgbaImage> {
    let bytes = fetch_bounded_bytes(client, url, MAX_IMAGE_BYTES).await?;
    let dyn_img = image::load_from_memory(&bytes).context("Failed to decode remote PNG/JPG")?;
    Ok(dyn_img.to_rgba8())
}

async fn download_and_install_plugin(
    client: &reqwest::Client,
    entry: &PluginEntry,
    raw_base: &str,
) -> Result<PathBuf> {
    let install_dir = plugin_install_dir(&entry.id)?;
    fs::create_dir_all(&install_dir)
        .with_context(|| format!("Failed to create {}", install_dir.display()))?;

    let mut wrote_manifest = false;
    for f in &entry.files {
        let rel_target = validate_safe_rel_path(&f.target)?;
        if rel_target == Path::new("manifest.json") {
            wrote_manifest = true;
        }
        let url = entry.resolve_asset_url(raw_base, &f.source);
        match fetch_bounded_bytes(client, &url, MAX_PLUGIN_FILE_BYTES).await {
            Ok(bytes) => {
                let dst = install_dir.join(&rel_target);
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&dst, &bytes)
                    .with_context(|| format!("Failed to write {}", dst.display()))?;
            }
            Err(err) => {
                if entry.optional {
                    return Err(err).with_context(|| format!("Failed to download {}", f.source));
                }
            }
        }
    }

    if !wrote_manifest {
        let manifest_json = serde_json::to_string_pretty(entry)
            .map_err(|e| anyhow!("Manifest serialize error: {e}"))?;
        fs::write(install_dir.join("manifest.json"), manifest_json)?;
    }

    Ok(install_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_REGISTRY: &str = r#"{
      "schema_version": 1,
      "repository": "https://github.com/julian-schulte/MiraLite-Plugins",
      "raw_base_url": "https://raw.githubusercontent.com/julian-schulte/MiraLite-Plugins/main/",
      "plugins": [
        {
          "id": "wow-forever",
          "name": "WoW Forever Bridge",
          "author": "MiraLite",
          "version": "1.0.0",
          "category": "gaming",
          "builtin_widget_kind": "wow",
          "optional": true,
          "tags": ["wow", "gold", "addon"],
          "short_description": "Live gold and bags",
          "full_description": "Complete description for WoW Forever.",
          "i18n": {
            "de": {
              "name": "WoW Forever Brücke",
              "short_description": "Live-Gold und Taschen"
            }
          },
          "icon": "plugins/wow-forever/icon.png",
          "screenshots": [
            {
              "path": "plugins/wow-forever/screenshots/01.png",
              "caption": "Main view",
              "caption_de": "Hauptansicht"
            }
          ],
          "files": [
            {
              "source": "plugins/wow-forever/addon/MiraD69Bridge/MiraD69Bridge.lua",
              "target": "addon/MiraD69Bridge/MiraD69Bridge.lua"
            }
          ]
        }
      ]
    }"#;

    #[test]
    fn parses_registry_and_localizes() {
        let reg: PluginRegistry = serde_json::from_str(SAMPLE_REGISTRY).expect("valid json");
        assert_eq!(reg.schema_version, 1);
        assert_eq!(reg.plugins.len(), 1);
        let p = &reg.plugins[0];
        assert_eq!(p.widget_kind(), Some(WidgetKind::Wow));
        assert_eq!(p.display_name(Language::En), "WoW Forever Bridge");
        assert_eq!(p.display_name(Language::De), "WoW Forever Brücke");
        assert_eq!(p.short_desc(Language::De), "Live-Gold und Taschen");
        assert_eq!(p.screenshots[0].caption_for(Language::De), "Hauptansicht");
        assert!(p.matches_query("taschen", Language::De));
        assert!(p.matches_query("addon", Language::En));
        assert!(!p.matches_query("bambu", Language::En));
        assert_eq!(
            p.resolve_asset_url(&reg.raw_base_url, &p.icon),
            "https://raw.githubusercontent.com/julian-schulte/MiraLite-Plugins/main/plugins/wow-forever/icon.png"
        );
    }

    #[test]
    fn rejects_unsafe_paths_and_ids() {
        assert!(validate_plugin_id("wow-forever").is_ok());
        assert!(validate_plugin_id("bambu_lab_2").is_ok());
        assert!(validate_plugin_id("").is_err());
        assert!(validate_plugin_id("../evil").is_err());
        assert!(validate_plugin_id("Upper").is_err());
        assert!(validate_plugin_id("a/b").is_err());

        assert!(validate_safe_rel_path("manifest.json").is_ok());
        assert!(validate_safe_rel_path("addon/MiraD69Bridge/MiraD69Bridge.lua").is_ok());
        assert!(validate_safe_rel_path("").is_err());
        assert!(validate_safe_rel_path("../escape.lua").is_err());
        assert!(validate_safe_rel_path("a/../../escape.lua").is_err());
        assert!(validate_safe_rel_path("/etc/passwd").is_err());
        assert!(validate_safe_rel_path(r"addon\evil.lua").is_err());

        // URL host & cleartext-HTTP allowlist checks
        assert!(is_allowed_remote_url(DEFAULT_REGISTRY_URL));
        assert!(!is_allowed_remote_url("http://raw.githubusercontent.com/julian-schulte/MiraLite-Plugins/main/registry.json"));
        assert!(!is_allowed_remote_url("https://evil.example/payload.exe"));
        assert!(!is_allowed_remote_url("https://raw.githubusercontent.com/julian-schulte/MiraLite-Plugins/main/../other"));
    }
}
