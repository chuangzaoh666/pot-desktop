use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

pub const APP_NAME: &str = "pot-rust";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    // Appearance
    pub app_theme: String,
    pub app_language: String,
    /// Legacy single-font fields, migrated into `app_fonts` on load.
    pub app_font: String,
    pub app_fallback_font: String,
    /// Ordered UI font-family priority list (highest priority first). The first
    /// family that contains a glyph supplies it, so a Latin monospace family
    /// can sit before a CJK family to get "Latin monospace, Chinese other".
    pub app_fonts: Vec<String>,
    /// Built-in base font roles disabled in developer mode.
    pub disabled_base_fonts: Vec<String>,
    /// When true, translation source/target reuse the UI font list.
    pub translate_share_ui_fonts: bool,
    /// Separate source/target font lists when `translate_share_ui_fonts` is false.
    /// `None` inherits the UI list.
    pub translate_source_fonts: Option<Vec<String>>,
    pub translate_target_fonts: Option<Vec<String>>,
    pub app_font_size: f32,
    /// Font size for the source/result text in the translation window.
    pub translate_source_font_size: f32,
    pub translate_target_font_size: f32,
    /// UI text weight: `regular`, `medium` or `bold`.
    pub app_font_weight: String,
    /// Translation source text weight (the input card in the translation window).
    pub translate_source_font_weight: String,
    /// Translation result text weight (service cards in the translation window).
    pub translate_target_font_weight: String,
    /// Whole-window UI zoom in percent (80–150). Added for this rebuild.
    pub app_ui_scale: f32,
    pub transparent: bool,
    pub dev_mode: bool,

    // General
    pub check_update: bool,
    /// File log threshold: `debug`, `info`, `warn` or `error`.
    pub log_level: String,

    // Translation
    #[serde(alias = "translate_service_list")]
    pub translate_engines: Vec<String>,
    pub translate_source_language: String,
    pub translate_target_language: String,
    pub translate_second_language: String,
    pub translate_detect_engine: String,
    pub translate_auto_copy: String,
    pub translate_close_on_blur: bool,
    pub translate_always_on_top: bool,
    pub translate_delete_newline: bool,
    pub translate_remember_language: bool,
    pub translate_remember_window_size: bool,
    pub translate_window_position: String,
    /// Stored window origin used when `translate_window_position` is
    /// `pre_state` (the original reads `translate_window_position_x` and
    /// `translate_window_position_y` at `0x62d389` / `0x62d3e0`).
    pub translate_window_position_x: i32,
    pub translate_window_position_y: i32,
    pub translate_window_size: Option<WindowSize>,
    pub hide_source: bool,
    pub hide_language: bool,
    /// Share of the translation window's body height used by the source card
    /// (0.15–0.85); the result list takes the rest. Dragged with the divider
    /// between the two, and editable in Settings → 翻译设置. Added for this
    /// rebuild, so it is not one of the original's keys.
    pub translate_source_ratio: f32,
    pub translate_hide_window: bool,
    pub incremental_translate: bool,
    pub dynamic_translate: bool,
    pub history_disable: bool,
    pub clipboard_monitor: bool,
    pub translate_window_width: f32,
    pub translate_window_height: f32,
    // Recognition
    pub recognize_service_list: Vec<String>,
    pub recognize_language: String,
    pub recognize_delete_newline: bool,
    pub recognize_auto_copy: bool,
    pub recognize_hide_window: bool,
    pub recognize_close_on_blur: bool,
    pub recognize_window_width: f32,
    pub recognize_window_height: f32,

    // Speech
    pub tts_service_list: Vec<String>,
    pub tts_request_path: String,

    // Collection (Anki/Eudic style plugins in the original)
    pub collection_service_list: Vec<String>,

    // Hotkeys (empty = not registered)
    pub hotkey_selection_translate: String,
    pub hotkey_input_translate: String,
    pub hotkey_ocr_recognize: String,
    pub hotkey_ocr_translate: String,

    // Server and proxy
    pub server_port: u16,
    pub proxy_enable: bool,
    pub proxy_host: String,
    pub proxy_port: String,
    pub proxy_username: String,
    pub proxy_password: String,
    pub no_proxy: String,
    pub tray_click_event: String,

    // Backup (local, WebDAV; the original also has Aliyun)
    pub backup_type: String,
    pub webdav_url: String,
    pub webdav_username: String,
    pub webdav_password: String,

    // Engine endpoints (kept editable so a blocked host can be replaced)
    pub google_url: String,
    pub lingva_url: String,
    pub mymemory_url: String,

    // Per-plugin settings: the values of a plugin's `needs` fields, keyed by the
    // plugin folder name (the original keeps them per service instance).
    #[serde(default)]
    pub plugin_configs: BTreeMap<String, Value>,

    /// Unknown top-level keys (the original's config keeps plugin settings at the
    /// top level, for example `plugin:plugin-baidu-ocr@hash`). They are folded into
    /// `plugin_configs` while loading and dropped from this map.
    #[serde(flatten)]
    #[serde(default)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WindowSize {
    #[serde(default)]
    pub width: f32,
    #[serde(default)]
    pub height: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            app_theme: "system".into(),
            // `pot::tray::update_tray` (`0x39fa70`) does
            // `config::get("app_language")` and, when the key is absent,
            // `config::set("app_language", "en")` (`0x39fb97`).
            app_language: crate::mechanics::APP_LANGUAGE.into(),
            app_font: "default".into(),
            app_fallback_font: "default".into(),
            app_fonts: Vec::new(),
            disabled_base_fonts: Vec::new(),
            translate_share_ui_fonts: true,
            translate_source_fonts: None,
            translate_target_fonts: None,
            app_font_size: 16.0,
            translate_source_font_size: 16.0,
            translate_target_font_size: 16.0,
            app_font_weight: "regular".into(),
            translate_source_font_weight: "regular".into(),
            translate_target_font_weight: "regular".into(),
            app_ui_scale: 100.0,
            transparent: true,
            dev_mode: false,
            check_update: true,
            log_level: "debug".into(),

            translate_engines: vec!["mymemory".into(), "local".into()],
            translate_source_language: "auto".into(),
            translate_target_language: "zh_cn".into(),
            translate_second_language: "en".into(),
            translate_detect_engine: "local".into(),
            translate_auto_copy: crate::mechanics::AUTO_COPY.into(),
            translate_close_on_blur: true,
            translate_always_on_top: false,
            translate_delete_newline: false,
            translate_remember_language: false,
            translate_remember_window_size: false,
            translate_window_position: crate::mechanics::POSITION_MOUSE.into(),
            translate_window_position_x: 0,
            translate_window_position_y: 0,
            translate_window_size: None,
            hide_source: false,
            hide_language: false,
            translate_source_ratio: 0.30,
            translate_hide_window: false,
            incremental_translate: false,
            dynamic_translate: false,
            history_disable: false,
            clipboard_monitor: crate::mechanics::CLIPBOARD_MONITOR,
            translate_window_width: crate::mechanics::TRANSLATE_W,
            translate_window_height: crate::mechanics::TRANSLATE_H,

            recognize_service_list: vec!["tesseract".into()],
            recognize_language: "auto".into(),
            recognize_delete_newline: false,
            recognize_auto_copy: false,
            recognize_hide_window: false,
            recognize_close_on_blur: false,
            recognize_window_width: crate::mechanics::RECOGNIZE_W,
            recognize_window_height: crate::mechanics::RECOGNIZE_H,

            tts_service_list: vec!["lingva_tts".into()],
            tts_request_path: "lingva.pot-app.com".into(),
            collection_service_list: Vec::new(),

            hotkey_selection_translate: String::new(),
            hotkey_input_translate: String::new(),
            hotkey_ocr_recognize: String::new(),
            hotkey_ocr_translate: String::new(),

            server_port: crate::mechanics::DEFAULT_PORT,
            proxy_enable: false,
            proxy_host: String::new(),
            proxy_port: String::new(),
            proxy_username: String::new(),
            proxy_password: String::new(),
            no_proxy: "localhost,127.0.0.1".into(),
            tray_click_event: "config".into(),

            backup_type: "local".into(),
            webdav_url: String::new(),
            webdav_username: String::new(),
            webdav_password: String::new(),

            google_url: "https://translate.google.com".into(),
            lingva_url: "https://lingva.pot-app.com".into(),
            mymemory_url: "https://api.mymemory.translated.net".into(),
            plugin_configs: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

pub fn base_dir() -> PathBuf {
    if let Some(dirs) = directories::ProjectDirs::from("", "", "pot-rs") {
        dirs.config_dir().to_path_buf()
    } else {
        PathBuf::from(".pot-rs")
    }
}

pub fn cache_dir() -> PathBuf {
    if let Some(dirs) = directories::ProjectDirs::from("", "", "pot-rs") {
        dirs.cache_dir().to_path_buf()
    } else {
        std::env::temp_dir().join("pot-rs")
    }
}

/// The log file shown by About > 查看日志. It sits next to `config.json` so the
/// person can find both from the same folder.
pub fn log_path() -> PathBuf {
    base_dir().join("pot-rust.log")
}

/// Writes via a temporary file in the same directory and renames it into place,
/// so a crash or kill cannot leave a truncated config/history file.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Current file log threshold. Higher number = more verbose.
static LOG_LEVEL: AtomicU8 = AtomicU8::new(3);

fn log_rank(level: &str) -> u8 {
    match level.to_ascii_lowercase().as_str() {
        "error" => 0,
        "warn" => 1,
        "info" => 2,
        "debug" => 3,
        _ => 3,
    }
}

pub fn set_log_level(level: &str) {
    LOG_LEVEL.store(log_rank(level), Ordering::Relaxed);
}

pub fn append_log_at(level: &str, message: &str) {
    if log_rank(level) > LOG_LEVEL.load(Ordering::Relaxed) {
        return;
    }
    let dir = base_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())
    {
        let _ = writeln!(file, "[{stamp}] {message}");
    }
}

/// Append one timestamped line to the log. Logging never fails the app.
pub fn append_log(message: &str) {
    append_log_at("info", message);
}

/// `~/.config/NeoPot`, where the patched original kept its settings. Read-only:
/// the rebuild only copies plugin values out of it.
pub fn neopot_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.config_dir().join("NeoPot"))
}

/// The folder name inside a service key: `plugin:plugin-x@ab12` → `plugin-x`.
/// `check_available` (`0x629070`) splits at `@`; NeoPot adds the `plugin:`
/// prefix, which this build strips as well.
pub fn service_folder(key: &str) -> String {
    crate::mechanics::service_name(key)
}

impl Config {
    pub fn path() -> PathBuf {
        base_dir().join("config.json")
    }

    /// `pot::config::is_first_run` (`0x62b7d0`) returns `store.map.len() == 0`
    /// (the pseudo-C reads the length field and returns `lVar2 == 0`). It is
    /// therefore true when `config.json` is missing **and** when the file exists
    /// but holds an empty object; only a non-empty map counts as configured.
    pub fn is_first_run() -> bool {
        match std::fs::read_to_string(Self::path()) {
            Ok(text) => serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v.as_object().map(|o| !o.is_empty()))
                .map(|configured| !configured)
                .unwrap_or(true),
            Err(_) => true,
        }
    }

    pub fn load() -> Self {
        let path = Self::path();
        let text = std::fs::read_to_string(&path).ok();
        let mut cfg = match &text {
            Some(text) => serde_json::from_str::<Config>(text).unwrap_or_default(),
            None => Self::default(),
        };
        cfg.absorb_legacy();
        cfg.migrate_fonts();
        cfg.migrate_translate_font_sizes(text.as_deref());
        cfg.ensure_window_defaults(text.as_deref());
        set_log_level(&cfg.log_level);
        if std::env::var_os("POT_DEBUG_PLUGIN_CONFIG").is_some() {
            eprintln!(
                "loaded plugin_configs: {}",
                serde_json::to_string(&cfg.plugin_configs).unwrap_or_default()
            );
        }
        cfg
    }

    /// Folds the original's config shape into the rebuild's shape:
    /// * top-level `plugin:<name>@<hash>` objects become plugin settings;
    /// * `translate_window_size` becomes the window width/height;
    /// * encrypted (`__neopot_secret`) values are emptied, because this build
    ///   cannot read Electron's safeStorage blob, and a wrong key is worse than
    ///   an empty field the person can fill in the settings page.
    fn absorb_legacy(&mut self) {
        let extra = std::mem::take(&mut self.extra);
        for (key, value) in extra {
            if key.starts_with("plugin:") {
                let folder = service_folder(&key);
                let cleaned = clean_secret(value.clone());
                merge_object(
                    self.plugin_configs.entry(folder).or_insert(Value::Null),
                    cleaned,
                );
                // Keep the exact instance key too: two instances of one plugin can
                // have different settings in the original.
                merge_object(
                    self.plugin_configs.entry(key).or_insert(Value::Null),
                    clean_secret(value),
                );
            }
        }
        if let Some(size) = self.translate_window_size.take() {
            if size.width > 0.0 {
                self.translate_window_width = size.width;
            }
            if size.height > 0.0 {
                self.translate_window_height = size.height;
            }
        }
    }

    /// Converts the old `app_font` + `app_fallback_font` pair into the ordered
    /// font list, keeping the previous order when `app_fonts` is absent.
    fn migrate_fonts(&mut self) {
        let mut fonts = Vec::new();
        let source: Vec<String> = if self.app_fonts.is_empty() {
            vec![self.app_font.clone(), self.app_fallback_font.clone()]
        } else {
            self.app_fonts.clone()
        };
        for name in source {
            let name = name.trim();
            if name.is_empty() || name == "default" {
                continue;
            }
            if !fonts.iter().any(|f: &String| f == name) {
                fonts.push(name.to_string());
            }
        }
        self.app_fonts = fonts;
    }

    /// Older configs tied translation text size to the UI font size. When the
    /// new independent fields are absent, inherit the old UI size once.
    fn migrate_translate_font_sizes(&mut self, on_disk: Option<&str>) {
        let Some(text) = on_disk else { return };
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
            return;
        };
        if !map.contains_key("translate_source_font_size") {
            self.translate_source_font_size = self.app_font_size;
        }
        if !map.contains_key("translate_target_font_size") {
            self.translate_target_font_size = self.app_font_size;
        }
    }

    /// The original fills these keys on first use and stores them:
    /// `pot::window::translate_window` (`0x62cec0`) reads
    /// `translate_window_width`/`translate_window_height`, and when a key is
    /// absent it calls `pot::config::set` (`0x62ab60`) with `0x15e` = 350 and
    /// `0x1a4` = 420. `pot::window::recognize_window` (`0x62e740`) does the same
    /// with `0x320` = 800 and `0x190` = 400. `pot::server::start_server`
    /// (`0x343a00`) reads `server_port` and writes `0xed9c` = 60828 when it is
    /// absent (`config::set` at `0x343a40`), so the port is stored in
    /// `config.json` as soon as the local server starts.
    /// `pot::tray::update_tray` (`0x39fa70`) writes `app_language = "en"`
    /// (`0x39fb97`–`0x39fbb5`), the 19-byte auto-copy key = `disable`
    /// (`0x3a01d5`–`0x3a01f3`, key at `0x1b446b6`, value at `0x1b44670`) and the
    /// 17-byte clipboard key = `false` (`0x3a09ec`, key at `0x1b44603`).
    /// The position keys are *not* written by `translate_window`: `mouse` and
    /// 0/0 exist only as the in-memory fallbacks at `0x62d260`, `0x62d39a` and
    /// `0x62d3f1`; only the width and height get a `config::set` call.
    /// Writing only the missing keys leaves every other value and unknown
    /// plugin block intact.
    fn ensure_window_defaults(&self, on_disk: Option<&str>) {
        // No file yet: the caller writes the complete default config, with the
        // installed plugin folders appended, instead of a partial one here.
        let Some(text) = on_disk else { return };
        let mut root: Value = match serde_json::from_str::<Value>(text) {
            // An unreadable or non-object file is left alone; the original only
            // creates a new config after its own load error, and overwriting
            // unknown user content would lose data.
            Ok(value @ Value::Object(_)) => value,
            _ => return,
        };
        let Some(map) = root.as_object_mut() else {
            return;
        };
        let mut changed = false;
        for (key, value) in [
            // `update_tray` (`0x39fa70`) writes these three when they are
            // missing: `app_language` = "en", `translate_auto_copy` =
            // "disable" and `clipboard_monitor` = false.
            ("app_language", Value::from(self.app_language.clone())),
            (
                "translate_auto_copy",
                Value::from(self.translate_auto_copy.clone()),
            ),
            ("clipboard_monitor", Value::from(self.clipboard_monitor)),
            ("translate_window_width", Value::from(self.translate_window_width)),
            ("translate_window_height", Value::from(self.translate_window_height)),
            ("recognize_window_width", Value::from(self.recognize_window_width)),
            ("recognize_window_height", Value::from(self.recognize_window_height)),
            // `pot::server::start_server` (`0x343a00`) stores the default port
            // 60828 (`0xed9c`) when the key is missing.
            ("server_port", Value::from(self.server_port)),
        ] {
            if !map.contains_key(key) {
                map.insert(key.to_string(), value);
                changed = true;
            }
        }
        if changed && std::env::var_os("POT_NO_SAVE").is_none() {
            if let Ok(text) = serde_json::to_string_pretty(&root) {
                let _ = write_atomic(&Self::path(), text.as_bytes());
            }
        }
    }

    pub fn save(&self) {
        // Saved-picture mode must never write the demo services or window
        // overrides into a real config file.
        set_log_level(&self.log_level);
        if std::env::var_os("POT_NO_SAVE").is_some() {
            return;
        }
        let mut copy = self.clone();
        copy.extra.clear();
        if let Ok(text) = serde_json::to_string_pretty(&copy) {
            let _ = write_atomic(&Self::path(), text.as_bytes());
        }
    }

    /// The settings handed to a plugin as `options.config`: the plugin's `needs`
    /// values plus `enable`, exactly like the original's service instance config.
    pub fn plugin_config(&self, name: &str, enable: bool) -> Value {
        let mut map = serde_json::Map::new();
        let folder = service_folder(name);
        // Values copied from the original's config first (keyed by the plugin
        // folder, a service instance, or `plugin:<folder>@hash`), then this
        // build's own settings on top.
        for (key, value) in &self.plugin_configs {
            let key_folder = service_folder(key);
            if key == name || key_folder == folder || key_folder == name {
                if let Value::Object(entries) = value {
                    for (k, v) in entries {
                        map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        // Read the original's config directly as well, so a person can keep using
        // their NeoPot plugin credentials without copying them by hand.
        if let Some(original) = original_plugin_config(name) {
            if let Value::Object(entries) = original {
                for (k, v) in entries {
                    map.entry(k).or_insert(v);
                }
            }
        }
        if enable {
            map.insert("enable".into(), Value::String("true".into()));
        }
        let value = Value::Object(map);
        if std::env::var_os("POT_DEBUG_PLUGIN_CONFIG").is_some() {
            eprintln!("plugin config {name}: {value}");
        }
        value
    }

    /// Copies the service lists (and a few window options) from NeoPot's
    /// `config.json`. Credentials are not copied: `plugin_config` already reads
    /// them from the original file, and encrypted values must be typed again.
    pub fn import_from_neopot(&mut self) -> Result<String, String> {
        let dir = neopot_dir().ok_or("No config folder")?;
        let text = std::fs::read_to_string(dir.join("config.json"))
            .map_err(|e| format!("Cannot read the old config: {e}"))?;
        let value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let map = value.as_object().ok_or("The old config is not an object")?;
        let mut count = 0usize;
        if let Some(Value::Array(items)) = map.get("translate_service_list") {
            let list = string_list(items);
            if !list.is_empty() {
                self.translate_engines = list;
                count += 1;
            }
        }
        for (key, target) in [
            ("recognize_service_list", &mut self.recognize_service_list),
            ("tts_service_list", &mut self.tts_service_list),
            ("collection_service_list", &mut self.collection_service_list),
        ] {
            if let Some(Value::Array(items)) = map.get(key) {
                let list = string_list(items);
                if !list.is_empty() {
                    *target = list;
                    count += 1;
                }
            }
        }
        for (key, target) in [
            ("translate_close_on_blur", &mut self.translate_close_on_blur),
            ("recognize_close_on_blur", &mut self.recognize_close_on_blur),
            ("translate_always_on_top", &mut self.translate_always_on_top),
        ] {
            if let Some(v) = map.get(key).and_then(|v| v.as_bool()) {
                *target = v;
                count += 1;
            }
        }
        if let Some(v) = map
            .get("translate_window_position")
            .and_then(|v| v.as_str())
        {
            self.translate_window_position = v.to_string();
            count += 1;
        }
        if let Some(size) = map.get("translate_window_size") {
            if let (Some(w), Some(h)) = (
                size.get("width").and_then(|v| v.as_f64()),
                size.get("height").and_then(|v| v.as_f64()),
            ) {
                self.translate_window_width = w as f32;
                self.translate_window_height = h as f32;
                count += 1;
            }
        }
        // Fold the original's plugin blocks in now, so the settings page shows
        // the Baidu keys immediately.
        self.absorb_legacy();
        self.save();
        Ok(format!("Imported {count} settings from the old version"))
    }

    pub fn set_plugin_field(&mut self, name: &str, key: &str, value: String) {        let entry = self
            .plugin_configs
            .entry(name.to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(serde_json::Map::new());
        }
        if let Value::Object(map) = entry {
            map.insert(key.to_string(), Value::String(value));
        }
    }
}

fn string_list(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

fn merge_object(target: &mut Value, incoming: Value) {
    if !target.is_object() {
        *target = Value::Object(serde_json::Map::new());
    }
    if let (Value::Object(dst), Value::Object(src)) = (target, incoming) {
        for (k, v) in src {
            dst.insert(k, v);
        }
    }
}

fn clean_secret(value: Value) -> Value {
    match value {
        Value::Object(mut map) => {
            if map
                .get("__neopot_secret")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                // Electron safeStorage is not readable here. Leave the field empty
                // instead of sending a blob as an API key.
                return Value::String(String::new());
            }
            for value in map.values_mut() {
                let old = std::mem::take(value);
                *value = clean_secret(old);
            }
            Value::Object(map)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(clean_secret).collect()),
        other => other,
    }
}

/// Cached parse of NeoPot's `config.json`, refreshed when its mtime changes.
/// `plugin_config` is called on every plugin translation; without this cache
/// each call read and parsed the whole old config.
static NEOPOT_CONFIG: OnceLock<Mutex<Option<(Option<std::time::SystemTime>, Option<Value>)>>> =
    OnceLock::new();

fn neopot_config() -> Option<Value> {
    let path = neopot_dir()?.join("config.json");
    let mtime = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok();
    let cache = NEOPOT_CONFIG.get_or_init(|| Mutex::new(None));
    if let Ok(mut slot) = cache.lock() {
        if let Some((cached_mtime, cached_value)) = slot.as_ref() {
            if *cached_mtime == mtime {
                return cached_value.clone();
            }
        }
        let value = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        *slot = Some((mtime, value.clone()));
        return value;
    }
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

/// Reads the original's `config.json` and returns the settings for one plugin
/// folder, whether they are stored under the folder name or a `plugin:` key.
fn original_plugin_config(name: &str) -> Option<Value> {
    let folder = service_folder(name);
    let value = neopot_config()?;
    let map = value.as_object()?;
    let mut merged = serde_json::Map::new();
    for (key, value) in map {
        if !key.starts_with("plugin:") {
            continue;
        }
        if service_folder(key) != folder {
            continue;
        }
        if let Value::Object(entries) = clean_secret(value.clone()) {
            for (k, v) in entries {
                merged.insert(k, v);
            }
        }
    }
    if merged.is_empty() {
        None
    } else {
        Some(Value::Object(merged))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub text: String,
    pub source: String,
    pub target: String,
    pub service: String,
    pub result: String,
    pub timestamp: i64,
}

pub fn history_path() -> PathBuf {
    base_dir().join("history.json")
}

pub fn load_history() -> Vec<HistoryEntry> {
    std::fs::read_to_string(history_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<HistoryEntry>>(&t).ok())
        .unwrap_or_default()
}

pub fn save_history(entries: &[HistoryEntry]) {
    if let Ok(text) = serde_json::to_string(entries) {
        let _ = write_atomic(&history_path(), text.as_bytes());
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_fields_are_visible_to_the_plugin_dialog_and_engine() {
        let mut cfg = Config::default();
        cfg.set_plugin_field("plugin-deepseek-translate", "apiKey", "sk-test-123".into());
        let config = cfg.plugin_config("plugin:plugin-deepseek-translate@hash", false);
        assert_eq!(
            crate::plugin::need_value(&config, "apiKey"),
            "sk-test-123",
            "a value saved from the edit dialog must reach options.config"
        );
    }
}
