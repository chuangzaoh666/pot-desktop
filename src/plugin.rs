//! The plugin system of the original: `.potext` archives that hold `info.json`,
//! `main.js` and an icon, copied into `<config>/plugins/<type>/<name>/` and run
//! as JavaScript.
//!
//! Compatibility notes (all read from the original 3.0.7 program: `install_plugin`
//! 0x479840, `get_plugin_list` 0x629c30, `check_available` 0x629070):
//! * a file is installed when its path ends with `potext`; after removing every
//!   `.potext` from the base name it must start with `plugin`; it must hold
//!   `info.json` with a `plugin_type` and a `main.js`, and is unpacked to
//!   `<config>/plugins/<plugin_type>/<file name without .potext>`;
//! * `plugin_type` is not checked against a list; the value is the folder name;
//! * listing a type deletes folders there whose name does not start with `plugin`;
//! * `main.js` keeps its function in a top-level declaration named like the
//!   type, and the host evaluates `main.js` + the type name to get it;
//! * the function receives `(text_or_base64, from_language, to_language, options)`
//!   and `options` is `{ config, detect, setResult, utils }`;
//! * `utils` is `{ tauriFetch, http, readBinaryFile, readTextFile, Database,
//!   CryptoJS, run, cacheDir, pluginDir, osType }`;
//! * returning a string is a plain translation; returning an object is a
//!   dictionary entry; calling `setResult` streams partial results.

use crate::config::{Config, base_dir};
use base64::Engine as _;
use rquickjs::{AsyncContext, AsyncRuntime, CatchResultExt, Function, Object, Promise, Value as JsValue};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const KINDS: [&str; 4] = ["translate", "recognize", "tts", "collection"];

/// `<config>/com.pot-app.desktop`, the folder the original keeps its plugins in.
pub fn config_base() -> PathBuf {
    if let Some(base) = directories::BaseDirs::new() {
        base.config_dir().join("com.pot-app.desktop")
    } else {
        base_dir()
    }
}

/// Folder that holds `plugins/<type>/<name>`. `POT_PLUGIN_DIR` overrides it so the
/// same binary can be pointed at a scratch folder while testing.
pub fn plugin_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("POT_PLUGIN_DIR") {
        return PathBuf::from(dir);
    }
    config_base().join("plugins")
}

pub fn kind_dir(kind: &str) -> PathBuf {
    plugin_root().join(kind)
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Need {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub display: String,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub options: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[allow(dead_code)]
pub struct PluginInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub plugin_type: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub display: String,
    #[serde(default)]
    pub homepage: String,
    #[serde(default)]
    pub needs: Vec<Need>,
    #[serde(default)]
    pub language: BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct Plugin {
    pub kind: String,
    pub name: String,
    pub dir: PathBuf,
    pub info: PluginInfo,
}

impl Plugin {
    pub fn title(&self) -> String {
        if self.info.display.trim().is_empty() {
            self.name.clone()
        } else {
            self.info.display.clone()
        }
    }

    /// A short badge for the service card, like the original's icon.
    pub fn badge(&self) -> String {
        self.title().chars().next().unwrap_or('P').to_uppercase().to_string()
    }

    /// A stable colour per plugin, so cards stay recognisable without the icon.
    pub fn color(&self) -> u32 {
        let mut hash: u32 = 2166136261;
        for byte in self.name.as_bytes() {
            hash ^= *byte as u32;
            hash = hash.wrapping_mul(16777619);
        }
        const PALETTE: [u32; 6] = [0x6d5dfc, 0x0f9d58, 0xd93025, 0x0078d4, 0xf29b30, 0x8e24aa];
        PALETTE[(hash as usize) % PALETTE.len()]
    }

}


struct PluginCacheData {
    by_kind: Vec<Vec<Plugin>>,
}

struct PluginCache {
    at: Instant,
    data: Arc<PluginCacheData>,
}

static PLUGIN_CACHE: OnceLock<Mutex<Option<PluginCache>>> = OnceLock::new();
const PLUGIN_CACHE_TTL: Duration = Duration::from_secs(2);

/// Drops the cached plugin metadata. Called after install/remove/restore so the
/// next UI frame sees the change immediately; external folder changes are picked
/// up by the short cache TTL.
pub fn invalidate_cache() {
    if let Some(cache) = PLUGIN_CACHE.get() {
        if let Ok(mut slot) = cache.lock() {
            *slot = None;
        }
    }
}

fn load_kind(kind: &str) -> Vec<Plugin> {
    let dir = kind_dir(kind);
    let mut plugins = read_kind_dir(&dir, true);
    if plugins.is_empty() {
        // Plugins installed for the patched original stay usable without copying
        // them: the rebuild reads NeoPot's folder as a fallback (never modifies it).
        if let Some(neo) = crate::config::neopot_dir() {
            plugins = read_kind_dir(&neo.join("plugins").join(kind), false);
        }
    }
    plugins.sort_by_key(|p| p.title().to_lowercase());
    plugins
}

fn cache_data() -> Arc<PluginCacheData> {
    let cache = PLUGIN_CACHE.get_or_init(|| Mutex::new(None));
    let Ok(mut slot) = cache.lock() else {
        return Arc::new(PluginCacheData {
            by_kind: KINDS.iter().map(|kind| load_kind(kind)).collect(),
        });
    };
    if let Some(snapshot) = slot.as_ref() {
        if snapshot.at.elapsed() < PLUGIN_CACHE_TTL {
            return Arc::clone(&snapshot.data);
        }
    }
    let data = Arc::new(PluginCacheData {
        by_kind: KINDS.iter().map(|kind| load_kind(kind)).collect(),
    });
    *slot = Some(PluginCache {
        at: Instant::now(),
        data: Arc::clone(&data),
    });
    data
}

fn cached_plugins() -> Vec<Plugin> {
    cache_data()
        .by_kind
        .iter()
        .flatten()
        .cloned()
        .collect()
}

pub fn list_kind(kind: &str) -> Vec<Plugin> {
    let Some(index) = KINDS.iter().position(|k| *k == kind) else {
        return Vec::new();
    };
    cache_data().by_kind.get(index).cloned().unwrap_or_default()
}

fn read_kind_dir(dir: &Path, clean: bool) -> Vec<Plugin> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut plugins: Vec<Plugin> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !name.starts_with("plugin") {
            // The original deletes every folder in plugins/<type> whose name
            // does not start with "plugin" ("Remove old plugin"). Only do that
            // in this rebuild's own folder, never in NeoPot's.
            if clean {
                let _ = std::fs::remove_dir_all(&path);
            }
            continue;
        }
        if let Some(plugin) = read_plugin_dir(dir, path) {
            plugins.push(plugin);
        }
    }
    plugins
}

fn read_plugin_dir(dir: &Path, path: PathBuf) -> Option<Plugin> {
    let name = path.file_name()?.to_str()?.to_string();
    let _ = dir;
    let info = std::fs::read_to_string(path.join("info.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<PluginInfo>(&text).ok())
        .unwrap_or_default();
    Some(Plugin {
        kind: path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string(),
        name,
        dir: path,
        info,
    })
}

pub fn installed() -> Vec<Plugin> {
    cached_plugins()
}

/// The builtin service names `pot::config::init_config` (`0x627560`) writes
/// into its four lists, in the original's order. The pointers are at
/// `0x627b59`–`0x627e91`; `simple_latex_ocr` (`0x1fc7120`), `bing`
/// (`0x1fc7be4`), `geminipro` (`0x1fc9ae1`), `niutrans` (`0x1fc7a50`) and
/// `anki` (`0x1fc7be8`) sit outside the contiguous `.rodata` block, so they
/// are easy to miss when reading the string table alone.
pub const BUILTIN_RECOGNIZE: [&str; 15] = [
    "baidu_ocr",
    "baidu_accurate_ocr",
    "baidu_img_ocr",
    "iflytek_ocr",
    "iflytek_intsig_ocr",
    "iflytek_latex_ocr",
    "qrcode",
    "simple_latex_ocr",
    "system",
    "tencent_ocr",
    "tencent_accurate_ocr",
    "tencent_img_ocr",
    "tesseract",
    "volcengine_ocr",
    "volcengine_multi_lang_ocr",
];
pub const BUILTIN_TRANSLATE: [&str; 21] = [
    "alibaba",
    "baidu",
    "baidu_field",
    "bing",
    "bing_dict",
    "caiyun",
    "cambridge_dict",
    "chatglm",
    "deepl",
    "ecdict",
    "lingva",
    "geminipro",
    "niutrans",
    "ollama",
    "openai",
    "google",
    "tencent",
    "transmart",
    "volcengine",
    "yandex",
    "youdao",
];
pub const BUILTIN_TTS: [&str; 1] = ["lingva_tts"];
pub const BUILTIN_COLLECTION: [&str; 2] = ["anki", "eudic"];

/// Counts used by `--mechanics-check`: the four lists `init_config`
/// (`0x627560`) and `check_available` (`0x629070`) work with.
pub fn builtin_service_counts() -> [(&'static str, usize); 4] {
    [
        ("recognize", BUILTIN_RECOGNIZE.len()),
        ("translate", BUILTIN_TRANSLATE.len()),
        ("tts", BUILTIN_TTS.len()),
        ("collection", BUILTIN_COLLECTION.len()),
    ]
}

/// This rebuild's own offline/keyless engines, which the 3.0.7 table does not
/// contain. They are accepted in addition to the measured names so a config
/// written by this build is never pruned.
const REBUILD_TRANSLATE: [&str; 2] = ["local", "mymemory"];

fn is_builtin(kind: &str, name: &str) -> bool {
    match kind {
        "translate" => BUILTIN_TRANSLATE.contains(&name) || REBUILD_TRANSLATE.contains(&name),
        "recognize" => BUILTIN_RECOGNIZE.contains(&name),
        "tts" => BUILTIN_TTS.contains(&name),
        "collection" => BUILTIN_COLLECTION.contains(&name),
        _ => false,
    }
}

/// The original's `check_available` rule, read at `0x629070` and called from
/// `init_config` (`0x627560`): every configured service is split at `@`; a
/// `plugin…` entry is kept only while its folder exists under `plugins/<type>`,
/// and any other entry is kept only while its name is in the builtin table
/// (the `'@'`-joined literal at `0x1fc99d4`, split at `0x6291ee`). The list is
/// saved back only when something was dropped.
///
/// This is also the rebuild's startup step: the original calls
/// `get_plugin_list` for `recognize`, `translate`, `tts` and `collection` and
/// keeps the folders that start with `plugin`; every such folder is offered as
/// a service, so a freshly copied plugin appears without editing config.json by
/// hand. Folders that disappeared are dropped.
pub fn prune_service_lists(cfg: &mut Config) {
    let mut changed = false;
    for (kind, list) in [
        ("translate", &mut cfg.translate_engines),
        ("recognize", &mut cfg.recognize_service_list),
        ("tts", &mut cfg.tts_service_list),
        ("collection", &mut cfg.collection_service_list),
    ] {
        let available: Vec<String> = list_kind(kind).into_iter().map(|p| p.name).collect();
        let before = list.len();
        list.retain(|key| {
            let name = service_name(key);
            if name.starts_with("plugin") {
                available.iter().any(|n| n == name)
            } else {
                is_builtin(kind, name)
            }
        });
        if list.len() != before {
            changed = true;
        }
    }
    if changed {
        cfg.save();
    }
}

/// First run only: `pot::config::init_config` (`0x627560`) appends the plugin
/// folders it found to the builtin defaults. Later starts must not do this
/// again, or a plugin the person removed would come back on every launch.
pub fn append_installed_plugins(cfg: &mut Config) {
    for (kind, list) in [
        ("translate", &mut cfg.translate_engines),
        ("recognize", &mut cfg.recognize_service_list),
        ("tts", &mut cfg.tts_service_list),
        ("collection", &mut cfg.collection_service_list),
    ] {
        for plugin in list_kind(kind) {
            if !list.iter().any(|key| service_name(key) == plugin.name) {
                list.push(plugin.name);
            }
        }
    }
}

/// `plugin.com.pot-app.lingva@ab12` → `plugin.com.pot-app.lingva`, the same rule
/// the original uses to split a service instance key. NeoPot writes the same key
/// as `plugin:plugin-x@hash`; the `plugin:` prefix is not part of the folder name.
pub fn service_name(key: &str) -> &str {
    let base = key.split('@').next().unwrap_or(key);
    base.strip_prefix("plugin:").unwrap_or(base)
}

pub fn is_plugin_key(key: &str) -> bool {
    key.starts_with("plugin")
}

pub fn find_any(key: &str) -> Option<Plugin> {
    let name = service_name(key);
    let data = cache_data();
    if let Some(plugin) = data
        .by_kind
        .iter()
        .flatten()
        .find(|p| p.name == name)
        .cloned()
    {
        return Some(plugin);
    }
    // A matching plugin may live only in NeoPot's folder even when this
    // rebuild's folder already holds other plugins.
    let neo = crate::config::neopot_dir()?;
    KINDS.iter().find_map(|kind| {
        read_kind_dir(&neo.join("plugins").join(kind), false)
            .into_iter()
            .find(|p| p.name == name)
    })
}

// ---------------------------------------------------------------------------
// Installing and removing
// ---------------------------------------------------------------------------

/// Installs `.potext` archives exactly like the original: the file name must start
/// with `plugin`, the archive must hold `info.json` (with `plugin_type`) and
/// `main.js`, and everything is unpacked under `plugins/<type>/<name>`.
/// Returns how many archives were installed.
pub fn install(paths: &[PathBuf]) -> Result<usize, String> {
    let mut count = 0;
    for path in paths {
        let text = path.to_string_lossy().to_string();
        if !text.ends_with(crate::mechanics::PLUGIN_SUFFIX) {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let name = file_name.replace(crate::mechanics::PLUGIN_DOT_SUFFIX, "");
        if !name.starts_with(crate::mechanics::PLUGIN_PREFIX) {
            return Err(crate::mechanics::PLUGIN_ERR_PREFIX.into());
        }
        let file = std::fs::File::open(path).map_err(|e| format!("{e}"))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{e}"))?;
        let plugin_type = {
            let mut entry = zip
                .by_name(crate::mechanics::PLUGIN_INFO)
                .map_err(|_| crate::mechanics::PLUGIN_ERR_INFO.to_string())?;
            let mut content = String::new();
            entry
                .read_to_string(&mut content)
                .map_err(|e| format!("{e}"))?;
            let value: Value = serde_json::from_str(&content).map_err(|e| format!("{e}"))?;
            value
                .get("plugin_type")
                .and_then(|v| v.as_str())
                .ok_or_else(|| crate::mechanics::PLUGIN_ERR_TYPE.to_string())?
                .to_string()
        };
        if zip.by_name(crate::mechanics::PLUGIN_MAIN).is_err() {
            return Err(crate::mechanics::PLUGIN_ERR_MAIN.into());
        }
        // install_plugin does not restrict plugin_type to translate/recognize/
        // tts/collection: the string from info.json is used as the folder name.
        // Keep that, but refuse a value that would escape plugins/<type>.
        if plugin_type.is_empty()
            || plugin_type == "."
            || plugin_type == ".."
            || plugin_type.contains('/')
            || plugin_type.contains('\\')
        {
            return Err("Invalid Plugin: invalid plugin type".into());
        }
        let target = kind_dir(&plugin_type).join(&name);
        // zip.extract() merges into an existing folder and keeps files that the
        // new archive does not contain, so do not delete the old copy first.
        std::fs::create_dir_all(&target).map_err(|e| format!("{e}"))?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| format!("{e}"))?;
            let Some(relative) = entry.enclosed_name() else {
                continue;
            };
            let out = target.join(relative);
            if entry.is_dir() {
                std::fs::create_dir_all(&out).map_err(|e| format!("{e}"))?;
                continue;
            }
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{e}"))?;
            }
            let mut data = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut data).map_err(|e| format!("{e}"))?;
            std::fs::write(&out, data).map_err(|e| format!("{e}"))?;
        }
        count += 1;
    }
    invalidate_cache();
    Ok(count)
}

pub fn remove(kind: &str, name: &str) -> Result<(), String> {
    if !name.starts_with("plugin") || name.contains('/') || name.contains('\\') {
        return Err("Invalid plugin name".into());
    }
    let dir = kind_dir(kind).join(name);
    if !dir.exists() {
        return Err(format!("{name} is not installed"));
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("{e}"))?;
    invalidate_cache();
    Ok(())
}

// ---------------------------------------------------------------------------
// Running a plugin
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub enum Call<'a> {
    Translate {
        text: &'a str,
        from: &'a str,
        to: &'a str,
        detect: &'a str,
    },
    Recognize {
        base64: &'a str,
        language: &'a str,
    },
    Tts {
        text: &'a str,
        language: &'a str,
    },
}

impl Call<'_> {
    fn args(&self) -> (String, String, String) {
        match self {
            Call::Translate { text, from, to, .. } => {
                (text.to_string(), from.to_string(), to.to_string())
            }
            Call::Recognize { base64, language } => {
                (base64.to_string(), language.to_string(), String::new())
            }
            Call::Tts { text, language } => {
                (text.to_string(), language.to_string(), String::new())
            }
        }
    }

    fn detect(&self) -> String {
        match self {
            Call::Translate { detect, .. } => detect.to_string(),
            _ => String::new(),
        }
    }
}

/// Translates with an installed plugin. `key` may carry an `@instance` suffix.
pub fn translate(
    key: &str,
    text: &str,
    from: &str,
    to: &str,
    detected: &str,
    cfg: &Config,
) -> Result<String, String> {
    let plugin = find_any(key).ok_or_else(|| format!("Unknown service: {key}"))?;
    // The original checks `from in language && to in language` before calling
    // the plugin; there is no fallback to the "auto" entry.
    let mapped_from = plugin
        .info
        .language
        .get(from)
        .cloned()
        .ok_or_else(|| "Language not supported".to_string())?;
    let mapped_to = plugin
        .info
        .language
        .get(to)
        .cloned()
        .ok_or_else(|| "Language not supported".to_string())?;
    let config = cfg.plugin_config(&plugin.name, true);
    let outcome = run(
        &plugin,
        "translate",
        Call::Translate {
            text: text.trim(),
            from: &mapped_from,
            to: &mapped_to,
            detect: detected,
        },
        &config,
        cfg,
    )?;
    let text = format_result(&outcome);
    if text.trim().is_empty() {
        Err("Empty answer".into())
    } else {
        Ok(text)
    }
}

/// Text recognition through a plugin; the picture is passed as base64 like the
/// original's `recognize` call.
pub fn recognize(key: &str, image: &Path, language: &str, cfg: &Config) -> Result<String, String> {
    let plugin = find_any(key).ok_or_else(|| format!("Unknown service: {key}"))?;
    let mapped = plugin
        .info
        .language
        .get(language)
        .cloned()
        .ok_or_else(|| "Language not supported".to_string())?;
    let bytes = std::fs::read(image).map_err(|e| format!("{e}"))?;
    // `pot::cmd::get_base64` (`0x478910`) encodes the cut picture and removes
    // CR/LF from the result, so plugins receive one plain base64 string.
    let base64 = base64::engine::general_purpose::STANDARD
        .encode(bytes)
        .replace("\r\n", "");
    // Only the translate call adds enable: "true"; recognize gets the plain
    // instance config.
    let config = cfg.plugin_config(&plugin.name, false);
    let outcome = run(
        &plugin,
        "recognize",
        Call::Recognize {
            base64: &base64,
            language: &mapped,
        },
        &config,
        cfg,
    )?;
    Ok(format_result(&outcome).trim().to_string())
}

/// Speech through a plugin. Plugin audio is either base64 text or a byte array.
pub fn tts(key: &str, text: &str, language: &str, cfg: &Config) -> Result<Vec<u8>, String> {
    let plugin = find_any(key).ok_or_else(|| format!("Unknown service: {key}"))?;
    let mapped = plugin
        .info
        .language
        .get(language)
        .cloned()
        .ok_or_else(|| "Language not supported".to_string())?;
    let config = cfg.plugin_config(&plugin.name, false);
    let outcome = run(
        &plugin,
        "tts",
        Call::Tts {
            text,
            language: &mapped,
        },
        &config,
        cfg,
    )?;
    match outcome {
        Value::String(text) => {
            let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            base64::engine::general_purpose::STANDARD
                .decode(cleaned)
                .map_err(|_| "The speech plugin did not return audio".to_string())
        }
        Value::Array(items) => {
            let mut bytes = Vec::with_capacity(items.len());
            for item in items {
                bytes.push(item.as_u64().unwrap_or(0) as u8);
            }
            if bytes.is_empty() {
                Err("The speech plugin did not return audio".into())
            } else {
                Ok(bytes)
            }
        }
        Value::Null => Err("The speech plugin did not return audio".into()),
        other => Err(format!("Unexpected speech result: {other}")),
    }
}

/// Turns a plugin answer into readable text: plain strings pass through, dictionary
/// objects (explanations / pronunciations / associations / sentences) are laid out
/// the way the original's result card shows them.
pub fn format_result(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Array(items) => items
            .iter()
            .map(format_result)
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(map) => {
            let has_dict = ["explanations", "pronunciations", "associations", "sentence"]
                .iter()
                .any(|k| map.contains_key(*k));
            if !has_dict {
                if let Some(text) = map.get("text").and_then(|v| v.as_str()) {
                    return text.to_string();
                }
                return serde_json::to_string_pretty(value).unwrap_or_default();
            }
            let mut lines: Vec<String> = Vec::new();
            if let Some(pronunciations) = map.get("pronunciations").and_then(|v| v.as_array()) {
                for item in pronunciations {
                    let symbol = item.get("symbol").and_then(|v| v.as_str()).unwrap_or("");
                    let region = item.get("region").and_then(|v| v.as_str()).unwrap_or("");
                    if symbol.is_empty() {
                        continue;
                    }
                    if region.is_empty() {
                        lines.push(format!("/{symbol}/"));
                    } else {
                        lines.push(format!("[{region}] /{symbol}/"));
                    }
                }
            }
            if !lines.is_empty() {
                lines.push(String::new());
            }
            if let Some(explanations) = map.get("explanations").and_then(|v| v.as_array()) {
                for item in explanations {
                    let trait_name = item.get("trait").and_then(|v| v.as_str()).unwrap_or("");
                    let explains = item
                        .get("explains")
                        .and_then(|v| v.as_array())
                        .map(|list| {
                            list.iter()
                                .filter_map(|v| v.as_str())
                                .collect::<Vec<_>>()
                                .join("；")
                        })
                        .unwrap_or_default();
                    if explains.is_empty() {
                        continue;
                    }
                    if trait_name.is_empty() {
                        lines.push(explains);
                    } else {
                        lines.push(format!("{trait_name}. {explains}"));
                    }
                }
            }
            if let Some(associations) = map.get("associations").and_then(|v| v.as_array()) {
                let joined = associations
                    .iter()
                    .filter_map(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                if !joined.is_empty() {
                    lines.push(String::new());
                    lines.push(joined);
                }
            }
            if let Some(sentences) = map.get("sentence").and_then(|v| v.as_array()) {
                let mut block = Vec::new();
                for item in sentences {
                    let source = item.get("source").and_then(|v| v.as_str()).unwrap_or("");
                    let target = item.get("target").and_then(|v| v.as_str()).unwrap_or("");
                    if source.is_empty() && target.is_empty() {
                        continue;
                    }
                    block.push(source.to_string());
                    block.push(target.to_string());
                }
                if !block.is_empty() {
                    lines.push(String::new());
                    lines.extend(block);
                }
            }
            lines.join("\n").trim().to_string()
        }
        other => other.to_string(),
    }
}

fn resolver(plugin: &Plugin) -> Arc<dyn Fn(&str) -> PathBuf + Send + Sync> {
    let root = config_base();
    let plugins = plugin_root();
    let plugin_dir = plugin.dir.clone();
    Arc::new(move |path: &str| {
        let path = path.strip_prefix("file://").unwrap_or(path);
        let candidate = PathBuf::from(path);
        if candidate.is_absolute() {
            return candidate;
        }
        // "plugins/<type>/<name>/…" is relative to the config folder, i.e. plugin_root()/…
        if let Some(rest) = path.strip_prefix("plugins/") {
            let inside = plugins.join(rest);
            if inside.exists() {
                return inside;
            }
        }
        let from_config = root.join(&candidate);
        if from_config.exists() {
            return from_config;
        }
        plugin_dir.join(candidate)
    })
}

fn os_type() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows_NT"
    } else if cfg!(target_os = "macos") {
        "Darwin"
    } else {
        "Linux"
    }
}

fn err_text(err: &rquickjs::Error) -> String {
    err.to_string()
}

/// Runs `main.js` of a plugin in a fresh JavaScript runtime, like the original's
/// `eval(script + " " + type)`.
fn run(
    plugin: &Plugin,
    kind: &str,
    call: Call<'_>,
    config: &Value,
    cfg: &Config,
) -> Result<Value, String> {
    let script = std::fs::read_to_string(plugin.dir.join("main.js"))
        .map_err(|e| format!("Cannot read main.js: {e}"))?;
    let (a, b, c) = call.args();
    let detect = call.detect();
    let proxy = if cfg.proxy_enable && !cfg.proxy_host.trim().is_empty() {
        Some((
            cfg.proxy_host.trim().to_string(),
            cfg.proxy_port.trim().parse::<u16>().unwrap_or(8080),
        ))
    } else {
        None
    };
    let cache = crate::config::cache_dir();
    let _ = std::fs::create_dir_all(&cache);
    let plugin_dir = plugin.dir.clone();
    let resolve = resolver(plugin);
    let http_agent = Arc::new(build_http_agent(proxy.clone()));
    let dbs: Arc<Mutex<BTreeMap<i64, rusqlite::Connection>>> = Arc::new(Mutex::new(BTreeMap::new()));
    let next_db = Arc::new(Mutex::new(1i64));
    let config_json = serde_json::to_string(config).unwrap_or_else(|_| "{}".into());

    let rt = AsyncRuntime::new().map_err(|e| format!("JavaScript runtime: {e}"))?;
    futures::executor::block_on(async {
        rt.set_memory_limit(128 * 1024 * 1024).await;
        rt.set_max_stack_size(2 * 1024 * 1024).await;
    });

    let outcome: Result<Value, String> = futures::executor::block_on(async {
        let ctx = AsyncContext::full(&rt)
            .await
            .map_err(|e| format!("JavaScript runtime: {e}"))?;
        ctx.async_with(async |ctx| -> Result<Value, String> {
            let globals = ctx.globals();
            let natives = Object::new(ctx.clone()).map_err(|e| err_text(&e))?;

            // HTTP used by utils.tauriFetch / utils.http.fetch. Reuse one agent
            // per plugin call so repeated fetches keep connections alive.
            let plugin_agent = http_agent.clone();
            natives
                .set(
                    "http",
                    Function::new(ctx.clone(), move |request: String| -> String {
                        http_request(&request, &plugin_agent)
                    })
                    .map_err(|e| err_text(&e))?,
                )
                .map_err(|e| err_text(&e))?;

            // File helpers used by utils.readTextFile / readBinaryFile.
            let read_resolve = resolve.clone();
            natives
                .set(
                    "readFile",
                    Function::new(ctx.clone(), move |path: String, binary: bool| -> String {
                        let full = read_resolve(&path);
                        match std::fs::read(&full) {
                            Ok(bytes) => {
                                if binary {
                                    json!({"bytes": bytes}).to_string()
                                } else {
                                    json!({"text": String::from_utf8_lossy(&bytes)}).to_string()
                                }
                            }
                            Err(e) => json!({"error": e.to_string()}).to_string(),
                        }
                    })
                    .map_err(|e| err_text(&e))?,
                )
                .map_err(|e| err_text(&e))?;

            // utils.run: a program executed inside the plugin folder.
            let run_dir = plugin_dir.clone();
            natives
                .set(
                    "run",
                    Function::new(
                        ctx.clone(),
                        move |command: String, args: String| -> String {
                            let args: Vec<String> = serde_json::from_str(&args).unwrap_or_default();
                            let mut cmd;
                            #[cfg(target_os = "windows")]
                            {
                                cmd = std::process::Command::new("cmd");
                                cmd.args(["/c", &command]);
                            }
                            #[cfg(not(target_os = "windows"))]
                            {
                                cmd = std::process::Command::new(&command);
                            }
                            let output = cmd.args(&args).current_dir(&run_dir).output();
                            match output {
                                Ok(out) => json!({
                                    "stdout": String::from_utf8_lossy(&out.stdout),
                                    "stderr": String::from_utf8_lossy(&out.stderr),
                                    "status": out.status.code().unwrap_or(-1),
                                })
                                .to_string(),
                                Err(e) => json!({"error": e.to_string()}).to_string(),
                            }
                        },
                    )
                    .map_err(|e| err_text(&e))?,
                )
                .map_err(|e| err_text(&e))?;

            // Database helpers (utils.Database), used by the offline dictionary plugins.
            let db_resolve = resolve.clone();
            let db_open = dbs.clone();
            let db_counter = next_db.clone();
            natives
                .set(
                    "dbOpen",
                    Function::new(ctx.clone(), move |path: String| -> String {
                        let raw = path.strip_prefix("sqlite:").unwrap_or(&path).to_string();
                        let full = db_resolve(&raw);
                        match rusqlite::Connection::open(&full) {
                            Ok(conn) => {
                                let mut counter = db_counter.lock().unwrap();
                                let id = *counter;
                                *counter += 1;
                                db_open.lock().unwrap().insert(id, conn);
                                json!({"id": id}).to_string()
                            }
                            Err(e) => json!({"error": e.to_string()}).to_string(),
                        }
                    })
                    .map_err(|e| err_text(&e))?,
                )
                .map_err(|e| err_text(&e))?;
            let db_query = dbs.clone();
            natives
                .set(
                    "dbQuery",
                    Function::new(
                        ctx.clone(),
                        move |id: i64, sql: String, params: String, select: bool| -> String {
                            let params: Vec<Value> =
                                serde_json::from_str(&params).unwrap_or_default();
                            let sql_params: Vec<rusqlite::types::Value> =
                                params.iter().map(to_sql_value).collect();
                            let map = db_query.lock().unwrap();
                            let Some(conn) = map.get(&id) else {
                                return json!({"error": "database is not open"}).to_string();
                            };
                            if select {
                                match query_rows(conn, &sql, &sql_params) {
                                    Ok(rows) => json!({"rows": rows}).to_string(),
                                    Err(e) => json!({"error": e}).to_string(),
                                }
                            } else {
                                match execute_sql(conn, &sql, &sql_params) {
                                    Ok(rows) => rows.to_string(),
                                    Err(e) => json!({"error": e}).to_string(),
                                }
                            }
                        },
                    )
                    .map_err(|e| err_text(&e))?,
                )
                .map_err(|e| err_text(&e))?;
            let db_close = dbs.clone();
            natives
                .set(
                    "dbClose",
                    Function::new(ctx.clone(), move |id: i64| {
                        db_close.lock().unwrap().remove(&id);
                    })
                    .map_err(|e| err_text(&e))?,
                )
                .map_err(|e| err_text(&e))?;

            // CryptoJS backing calls.
            natives
                .set(
                    "hash",
                    Function::new(ctx.clone(), move |algo: String, value: String, key: String| -> String {
                        crypto_hash(&algo, &value, &key)
                    })
                    .map_err(|e| err_text(&e))?,
                )
                .map_err(|e| err_text(&e))?;
            natives
                .set(
                    "base64",
                    Function::new(ctx.clone(), move |bytes: String| -> String {
                        let data: Vec<u8> = serde_json::from_str(&bytes).unwrap_or_default();
                        base64::engine::general_purpose::STANDARD.encode(data)
                    })
                    .map_err(|e| err_text(&e))?,
                )
                .map_err(|e| err_text(&e))?;

            // utils.openUrl, used by the `openHomepage` export of plugins.
            natives
                .set(
                    "openUrl",
                    Function::new(ctx.clone(), move |url: String| -> String {
                        open_url(&url);
                        String::new()
                    })
                    .map_err(|e| err_text(&e))?,
                )
                .map_err(|e| err_text(&e))?;


            globals.set("__pot", natives).map_err(|e| err_text(&e))?;

            let env = Object::new(ctx.clone()).map_err(|e| err_text(&e))?;
            env.set("cacheDir", cache.to_string_lossy().to_string())
                .map_err(|e| err_text(&e))?;
            env.set("pluginDir", plugin_dir.to_string_lossy().to_string())
                .map_err(|e| err_text(&e))?;
            env.set("osType", os_type()).map_err(|e| err_text(&e))?;
            globals.set("__potEnv", env).map_err(|e| err_text(&e))?;

            ctx.eval::<(), _>(PRELUDE).map_err(|e| err_text(&e))?;

            let source = format!("{}\n;{}", strip_esm(&script), kind);
            let func: Function = ctx.eval(source).map_err(|e| {
                let caught = ctx.catch();
                format!(
                    "Plugin main.js failed: {}",
                    describe_caught(&ctx, caught).unwrap_or_else(|| err_text(&e))
                )
            })?;
            let options = format!(
                "globalThis.__potKind = {}; globalThis.__potOptions = {{config: {config_json}, detect: {}, setResult: function(v) {{ globalThis.__potLast = v; }}, utils: __potUtils()}};",
                serde_json::to_string(kind).unwrap_or_else(|_| "\"\"".into()),
                serde_json::to_string(&detect).unwrap_or_else(|_| "\"\"".into())
            );
            ctx.eval::<(), _>(options).map_err(|e| err_text(&e))?;
            globals.set("__potFn", func).map_err(|e| err_text(&e))?;

            let call = format!(
                "__potRun({}, {}, {}, __potOptions)",
                js_str(&a),
                js_str(&b),
                js_str(&c)
            );
            let promise: Promise = ctx.eval(call).map_err(|e| err_text(&e))?;
            let _: JsValue = promise
                .into_future::<JsValue>()
                .await
                .catch(&ctx)
                .map_err(|_| "The plugin failed".to_string())?;

            let outcome: String = ctx
                .eval("__potOutcome()")
                .map_err(|e| err_text(&e))?;
            let parsed: Value = serde_json::from_str(&outcome).unwrap_or(Value::Null);
            if let Some(error) = parsed.get("error").and_then(|v| v.as_str()) {
                if !error.is_empty() {
                    return Err(error.to_string());
                }
            }
            Ok(parsed.get("value").cloned().unwrap_or(Value::Null))
        })
        .await
    });

    // Close anything the plugin left open.
    if let Ok(mut map) = dbs.lock() {
        map.clear();
    }
    outcome
}

/// Turns an ES-module `main.js` into a script QuickJS can evaluate: export
/// statements are removed (the host already knows the function name), a default
/// export is kept as `globalThis.__potDefault`, and top-level `import`
/// statements are dropped because plugins ship no module graph.
fn strip_esm(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut i = 0usize;
    let mut quote: Option<char> = None;
    let mut line_comment = false;
    let mut block_comment = false;
    let mut prev_ident = false;

    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied().unwrap_or('\0');

        if line_comment {
            out.push(c);
            if c == '\n' {
                line_comment = false;
            }
            i += 1;
            continue;
        }
        if block_comment {
            out.push(c);
            if c == '*' && next == '/' {
                out.push('/');
                i += 2;
                block_comment = false;
            } else {
                i += 1;
            }
            continue;
        }
        if let Some(q) = quote {
            out.push(c);
            if c == '\\' {
                if i + 1 < chars.len() {
                    out.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
            } else if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '/' && next == '/' {
            line_comment = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '/' && next == '*' {
            block_comment = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '\'' || c == '"' || c == '`' {
            quote = Some(c);
            out.push(c);
            i += 1;
            continue;
        }

        if is_ident_start(c) && !prev_ident {
            let start = i;
            let mut end = i;
            while end < chars.len() && is_ident_char(chars[end]) {
                end += 1;
            }
            let word: String = chars[start..end].iter().collect();
            if word == "export" {
                let mut k = end;
                while k < chars.len() && chars[k].is_whitespace() {
                    k += 1;
                }
                if k < chars.len() && chars[k] == '{' {
                    // `export { translate, openHomepage };`
                    let mut depth = 0usize;
                    while k < chars.len() {
                        if chars[k] == '{' {
                            depth += 1;
                        } else if chars[k] == '}' {
                            depth -= 1;
                            if depth == 0 {
                                k += 1;
                                break;
                            }
                        }
                        k += 1;
                    }
                    while k < chars.len() && (chars[k].is_whitespace() || chars[k] == ';') {
                        k += 1;
                    }
                    i = k;
                    prev_ident = false;
                    continue;
                }
                // After `export `: `default …`, `async function`, `function`, `const`…
                let mut d = k;
                let mut word2 = String::new();
                while d < chars.len() && is_ident_char(chars[d]) {
                    word2.push(chars[d]);
                    d += 1;
                }
                if word2 == "default" {
                    let mut r = d;
                    while r < chars.len() && chars[r].is_whitespace() {
                        r += 1;
                    }
                    let mut word3 = String::new();
                    let mut e = r;
                    while e < chars.len() && is_ident_char(chars[e]) {
                        word3.push(chars[e]);
                        e += 1;
                    }
                    if matches!(word3.as_str(), "function" | "class" | "async") {
                        // Keep the declaration; only `export default` goes away.
                        i = r;
                    } else {
                        out.push_str("globalThis.__potDefault = ");
                        i = r;
                    }
                } else {
                    // `export function f`, `export const x`, …: drop `export`.
                    i = k;
                }
                prev_ident = false;
                continue;
            }
            if word == "import" && at_statement_start(&out) {
                // Drop the whole statement up to the end of the line or a semicolon.
                let mut k = end;
                let mut depth = 0i32;
                while k < chars.len() {
                    match chars[k] {
                        '(' | '[' | '{' => depth += 1,
                        ')' | ']' | '}' => depth -= 1,
                        ';' if depth <= 0 => {
                            k += 1;
                            break;
                        }
                        '\n' if depth <= 0 => break,
                        _ => {}
                    }
                    k += 1;
                }
                i = k;
                prev_ident = false;
                continue;
            }
            out.push_str(&word);
            i = end;
            prev_ident = true;
            continue;
        }

        out.push(c);
        prev_ident = is_ident_char(c);
        i += 1;
    }
    out
}

fn at_statement_start(out: &str) -> bool {
    out.trim_end_matches([' ', '\t']).ends_with('\n') || out.trim().is_empty()
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

fn describe_caught(ctx: &rquickjs::Ctx<'_>, caught: JsValue<'_>) -> Option<String> {    if let Some(text) = caught.as_string() {
        return Some(text.to_string().unwrap_or_default());
    }
    if let Some(object) = caught.as_object() {
        let message: Option<String> = object.get("message").ok();
        let stack: Option<String> = object.get("stack").ok();
        if let Some(message) = message {
            return Some(match stack {
                Some(stack) if !stack.is_empty() => format!("{message}\n{stack}"),
                _ => message,
            });
        }
    }
    let _ = ctx;
    None
}

fn js_str(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
}

// ---------------------------------------------------------------------------
// Native helpers
// ---------------------------------------------------------------------------

fn encode_pairs(map: &BTreeMap<String, String>) -> String {
    map.iter()
        .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn build_http_agent(proxy: Option<(String, u16)>) -> ureq::Agent {
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(30))
        .timeout_write(Duration::from_secs(30));
    if let Some((host, port)) = proxy {
        if let Ok(p) = ureq::Proxy::new(format!("http://{host}:{port}")) {
            builder = builder.proxy(p);
        }
    }
    builder.build()
}

fn http_request(request: &str, agent: &ureq::Agent) -> String {
    #[derive(Deserialize)]
    struct Request {
        #[serde(default)]
        method: String,
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
        #[serde(default)]
        query: Option<BTreeMap<String, String>>,
        #[serde(default)]
        body: Option<Body>,
    }
    #[derive(Deserialize)]
    #[serde(tag = "type", content = "payload")]
    enum Body {
        Json(Value),
        Text(String),
        Form(BTreeMap<String, String>),
        Bytes(Vec<u8>),
    }

    let Ok(req) = serde_json::from_str::<Request>(request) else {
        return json!({"ok": false, "status": 0, "data": "bad request", "headers": {}})
            .to_string();
    };
    let mut url = req.url.clone();
    if let Some(query) = &req.query {
        let encoded = encode_pairs(query);
        if !encoded.is_empty() {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&encoded);
        }
    }
    let method = if req.method.is_empty() {
        "GET".to_string()
    } else {
        req.method.to_uppercase()
    };
    let mut request = agent.request(&method, &url);
    for (name, value) in &req.headers {
        request = request.set(name, value);
    }
    let response = match req.body {
        None => request.call(),
        Some(Body::Json(value)) => {
            if !req
                .headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("content-type"))
            {
                request = request.set("Content-Type", "application/json");
            }
            request.send_string(&value.to_string())
        }
        Some(Body::Text(text)) => request.send_string(&text),
        Some(Body::Form(fields)) => {
            if !req
                .headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("content-type"))
            {
                request = request.set("Content-Type", "application/x-www-form-urlencoded");
            }
            request.send_string(&encode_pairs(&fields))
        }
        Some(Body::Bytes(bytes)) => request.send_bytes(&bytes),
    };

    let (status, content_type, body) = match response {
        Ok(resp) => {
            let status = resp.status();
            let content_type = resp.header("content-type").unwrap_or("").to_string();
            let body = resp.into_string().unwrap_or_default();
            (status, content_type, body)
        }
        Err(ureq::Error::Status(status, resp)) => {
            let content_type = resp.header("content-type").unwrap_or("").to_string();
            let body = resp.into_string().unwrap_or_default();
            (status, content_type, body)
        }
        Err(e) => {
            return json!({
                "ok": false,
                "status": 0,
                "data": format!("Network error: {e}"),
                "headers": {},
                "url": url,
            })
            .to_string();
        }
    };
    let parsed = if content_type.to_lowercase().contains("json") {
        serde_json::from_str(&body).unwrap_or(Value::String(body.clone()))
    } else {
        Value::String(body.clone())
    };
    json!({
        "ok": (200..300).contains(&status),
        "status": status,
        "data": parsed,
        "headers": {"content-type": content_type},
        "url": url,
    })
    .to_string()
}

fn to_sql_value(value: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sql;
    match value {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(*b as i64),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Sql::Integer(i)
            } else {
                Sql::Real(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => Sql::Text(s.clone()),
        other => Sql::Text(other.to_string()),
    }
}

fn query_rows(
    conn: &rusqlite::Connection,
    sql: &str,
    params: &[rusqlite::types::Value],
) -> Result<Vec<Value>, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let columns: Vec<String> = stmt.column_names().map(|name| name.to_string()).collect();
    let mut rows = stmt
        .query(rusqlite::params_from_iter(params.iter()))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        let mut item = serde_json::Map::new();
        for (index, name) in columns.iter().enumerate() {
            let value = row.get_ref(index).map_err(|e| e.to_string())?;
            let value = match value {
                rusqlite::types::ValueRef::Null => Value::Null,
                rusqlite::types::ValueRef::Integer(i) => json!(i),
                rusqlite::types::ValueRef::Real(f) => json!(f),
                rusqlite::types::ValueRef::Text(t) => {
                    json!(String::from_utf8_lossy(t).to_string())
                }
                rusqlite::types::ValueRef::Blob(b) => {
                    json!(base64::engine::general_purpose::STANDARD.encode(b))
                }
            };
            item.insert(name.clone(), value);
        }
        out.push(Value::Object(item));
    }
    Ok(out)
}

fn execute_sql(
    conn: &rusqlite::Connection,
    sql: &str,
    params: &[rusqlite::types::Value],
) -> Result<Value, String> {
    let affected = conn
        .execute(sql, rusqlite::params_from_iter(params.iter()))
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "rowsAffected": affected,
        "lastInsertId": conn.last_insert_rowid(),
    }))
}

fn crypto_hash(algo: &str, value: &str, key: &str) -> String {
    use hmac::{Hmac, Mac};
    use md5::{Digest, Md5};
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
    match algo.to_uppercase().as_str() {
        "MD5" => hex(&Md5::digest(value.as_bytes())),
        "SHA1" => hex(&sha1::Sha1::digest(value.as_bytes())),
        "SHA256" => hex(&sha2::Sha256::digest(value.as_bytes())),
        "HMACMD5" => {
            let mut mac = match Hmac::<Md5>::new_from_slice(key.as_bytes()) {
                Ok(m) => m,
                Err(_) => return String::new(),
            };
            mac.update(value.as_bytes());
            hex(&mac.finalize().into_bytes())
        }
        "HMACSHA1" => {
            let mut mac = match Hmac::<sha1::Sha1>::new_from_slice(key.as_bytes()) {
                Ok(m) => m,
                Err(_) => return String::new(),
            };
            mac.update(value.as_bytes());
            hex(&mac.finalize().into_bytes())
        }
        "HMACSHA256" => {
            let mut mac = match Hmac::<sha2::Sha256>::new_from_slice(key.as_bytes()) {
                Ok(m) => m,
                Err(_) => return String::new(),
            };
            mac.update(value.as_bytes());
            hex(&mac.finalize().into_bytes())
        }
        _ => String::new(),
    }
}

/// JavaScript side of the host: the `utils` object the original hands to plugins,
/// plus a small CryptoJS stand-in and the promise plumbing.
const PRELUDE: &str = r##"
(function () {
    const env = globalThis.__potEnv;
    // Tiny web-platform shims: plugins are written for a WebView and expect
    // TextEncoder/TextDecoder, atob/btoa and crypto.randomUUID.
    function utf8Encode(text) {
        const bytes = [];
        for (const ch of String(text)) {
            const code = ch.codePointAt(0);
            if (code < 0x80) bytes.push(code);
            else if (code < 0x800) bytes.push(0xc0 | (code >> 6), 0x80 | (code & 63));
            else if (code < 0x10000) bytes.push(0xe0 | (code >> 12), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
            else bytes.push(0xf0 | (code >> 18), 0x80 | ((code >> 12) & 63), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63));
        }
        return Uint8Array.from(bytes);
    }
    function utf8Decode(input) {
        const bytes = input instanceof Uint8Array ? input : Uint8Array.from(input || []);
        let text = '';
        for (let i = 0; i < bytes.length; ) {
            const b = bytes[i++];
            let code;
            if (b < 0x80) code = b;
            else if (b < 0xe0) code = ((b & 31) << 6) | (bytes[i++] & 63);
            else if (b < 0xf0) code = ((b & 15) << 12) | ((bytes[i++] & 63) << 6) | (bytes[i++] & 63);
            else code = ((b & 7) << 18) | ((bytes[i++] & 63) << 12) | ((bytes[i++] & 63) << 6) | (bytes[i++] & 63);
            text += String.fromCodePoint(code);
        }
        return text;
    }
    if (typeof globalThis.TextEncoder === 'undefined') {
        globalThis.TextEncoder = function () {};
        globalThis.TextEncoder.prototype.encode = function (value) { return utf8Encode(value); };
        globalThis.TextEncoder.prototype.encodeInto = function (value, target) {
            const bytes = utf8Encode(value);
            target.set(bytes);
            return { read: String(value).length, written: bytes.length };
        };
    }
    if (typeof globalThis.TextDecoder === 'undefined') {
        globalThis.TextDecoder = function () {};
        globalThis.TextDecoder.prototype.decode = function (value) { return utf8Decode(value); };
    }
    if (typeof globalThis.atob === 'undefined') {
        globalThis.atob = function (text) {
            const table = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
            let output = '';
            let buffer = 0;
            let bits = 0;
            for (const character of String(text)) {
                if (character === '=') break;
                const value = table.indexOf(character);
                if (value < 0) continue;
                buffer = (buffer << 6) | value;
                bits += 6;
                if (bits >= 8) {
                    bits -= 8;
                    output += String.fromCharCode((buffer >> bits) & 0xff);
                }
            }
            return output;
        };
    }
    if (typeof globalThis.btoa === 'undefined') {
        globalThis.btoa = function (text) {
            const table = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
            const bytes = Array.from(String(text)).map((c) => c.charCodeAt(0) & 0xff);
            let output = '';
            for (let i = 0; i < bytes.length; i += 3) {
                const a = bytes[i];
                const b = i + 1 < bytes.length ? bytes[i + 1] : 0;
                const c = i + 2 < bytes.length ? bytes[i + 2] : 0;
                output += table[a >> 2] + table[((a & 3) << 4) | (b >> 4)]
                    + (i + 1 < bytes.length ? table[((b & 15) << 2) | (c >> 6)] : '=')
                    + (i + 2 < bytes.length ? table[c & 63] : '=');
            }
            return output;
        };
    }
    if (typeof globalThis.crypto === 'undefined') globalThis.crypto = {};
    if (typeof globalThis.crypto.getRandomValues !== 'function') {
        globalThis.crypto.getRandomValues = function (array) {
            for (let i = 0; i < array.length; i += 1) array[i] = Math.floor(Math.random() * 256);
            return array;
        };
    }
    if (typeof globalThis.crypto.randomUUID !== 'function') {
        globalThis.crypto.randomUUID = function () {
            const hex = '0123456789abcdef';
            let out = '';
            for (let i = 0; i < 32; i += 1) {
                if (i === 8 || i === 12 || i === 16 || i === 20) out += '-';
                out += hex[Math.floor(Math.random() * 16)];
            }
            return out;
        };
    }
    function parse(text) {
        const value = JSON.parse(text);
        if (value && value.error) throw new Error(value.error);
        return value;
    }
    async function tauriFetch(url, options) {
        options = options || {};
        let body = options.body;
        let payload = null;
        if (body && typeof body === 'object' && body.type) {
            payload = { type: body.type, payload: body.payload };
        }
        const request = {
            method: (options.method || 'GET').toUpperCase(),
            url: String(url),
            headers: options.headers || {},
            query: options.query || null,
            body: payload,
        };
        const res = parse(__pot.http(JSON.stringify(request)));
        return { ok: res.ok, status: res.status, data: res.data, headers: res.headers || {}, url: res.url };
    }
    const http = {
        fetch: tauriFetch,
        Body: {
            json: (value) => ({ type: 'Json', payload: value }),
            text: (value) => ({ type: 'Text', payload: value }),
            form: (value) => ({ type: 'Form', payload: value }),
            bytes: (value) => ({ type: 'Bytes', payload: Array.from(value || []) }),
        },
        ResponseType: { JSON: 'Json', Text: 'Text', Binary: 'Binary' },
        getClient: function () { return { fetch: tauriFetch, drop: async function () {} }; },
    };
    function readTextFile(path) {
        const res = parse(__pot.readFile(String(path), false));
        return res.text;
    }
    function readBinaryFile(path) {
        const res = parse(__pot.readFile(String(path), true));
        return Uint8Array.from(res.bytes || []);
    }
    function run(cmd, args) {
        return parse(__pot.run(String(cmd), JSON.stringify(args || [])));
    }
    function openUrl(url) {
        __pot.openUrl(String(url));
    }
    const Database = {
        load: async function (path) {
            const res = parse(__pot.dbOpen(String(path)));
            const id = res.id;
            return {
                select: async function (sql, params) {
                    const out = parse(__pot.dbQuery(id, String(sql), JSON.stringify(params || []), true));
                    return out.rows || [];
                },
                execute: async function (sql, params) {
                    const out = parse(__pot.dbQuery(id, String(sql), JSON.stringify(params || []), false));
                    return { rowsAffected: out.rowsAffected, lastInsertId: out.lastInsertId };
                },
                close: async function () { __pot.dbClose(id); },
            };
        },
        get: async function (path) { return Database.load(path); },
    };
    function hexToBytes(hex) {
        const out = [];
        for (let i = 0; i + 1 < hex.length; i += 2) out.push(parseInt(hex.substr(i, 2), 16));
        return out;
    }
    function bytesToHex(bytes) {
        return Array.from(bytes).map((b) => (b < 16 ? '0' : '') + b.toString(16)).join('');
    }
    function utf8Bytes(text) {
        return Array.from(new TextEncoder().encode(text));
    }
    function makeWordArray(hex) {
        const bytes = hexToBytes(hex);
        const array = {
            sigBytes: bytes.length,
            words: [],
            _hex: hex,
            toString: function (encoder) {
                return encoder ? encoder.stringify(this) : hex;
            },
            concat: function (other) { return makeWordArray(hex + other._hex); },
        };
        for (let i = 0; i < bytes.length; i += 4) {
            array.words.push(((bytes[i] || 0) << 24) | ((bytes[i + 1] || 0) << 16) | ((bytes[i + 2] || 0) << 8) | (bytes[i + 3] || 0));
        }
        return array;
    }
    function wordArrayFromBytes(bytes) {
        return makeWordArray(bytesToHex(bytes));
    }
    const enc = {
        Hex: { stringify: (wordArray) => wordArray._hex, parse: (text) => makeWordArray(String(text)) },
        Base64: {
            stringify: (wordArray) => __pot.base64(JSON.stringify(hexToBytes(wordArray._hex))),
            parse: (text) => {
                const binary = atobSafe(String(text));
                return wordArrayFromBytes(binary);
            },
        },
        Utf8: {
            stringify: (wordArray) => new TextDecoder().decode(Uint8Array.from(hexToBytes(wordArray._hex))),
            parse: (text) => wordArrayFromBytes(utf8Bytes(String(text))),
        },
        Latin1: {
            stringify: (wordArray) => String.fromCharCode.apply(null, hexToBytes(wordArray._hex)),
            parse: (text) => wordArrayFromBytes(Array.from(String(text)).map((c) => c.charCodeAt(0))),
        },
    };
    function atobSafe(text) {
        const table = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
        const bytes = [];
        let buffer = 0;
        let bits = 0;
        for (const character of text) {
            if (character === '=') break;
            const value = table.indexOf(character);
            if (value < 0) continue;
            buffer = (buffer << 6) | value;
            bits += 6;
            if (bits >= 8) {
                bits -= 8;
                bytes.push((buffer >> bits) & 0xff);
            }
        }
        return bytes;
    }
    function digest(algo, value, key) {
        const text = typeof value === 'string' ? value : value.toString();
        return makeWordArray(__pot.hash(algo, text, key === undefined ? '' : String(key)));
    }
    const CryptoJS = {
        MD5: (value) => digest('MD5', value),
        SHA1: (value) => digest('SHA1', value),
        SHA256: (value) => digest('SHA256', value),
        HmacMD5: (value, key) => digest('HMACMD5', value, key),
        HmacSHA1: (value, key) => digest('HMACSHA1', value, key),
        HmacSHA256: (value, key) => digest('HMACSHA256', value, key),
        enc: enc,
        lib: { WordArray: { create: (bytes) => wordArrayFromBytes(Array.from(bytes || [])) } },
    };
    globalThis.__potUtils = function () {
        return {
            tauriFetch: tauriFetch,
            http: http,
            readTextFile: readTextFile,
            readBinaryFile: readBinaryFile,
            Database: Database,
            CryptoJS: CryptoJS,
            run: run,
            openUrl: openUrl,
            cacheDir: env.cacheDir,
            pluginDir: env.pluginDir,
            osType: env.osType,
        };
    };
    globalThis.__potRun = async function (a, b, c, options) {
        globalThis.__potError = null;
        globalThis.__potLast = null;
        globalThis.__potOut = null;
        try {
            const out = globalThis.__potKind === 'translate'
                ? await globalThis.__potFn(a, b, c, options)
                : await globalThis.__potFn(a, b, options);
            globalThis.__potOut = (out === undefined || out === null) ? globalThis.__potLast : out;
        } catch (e) {
            let message;
            if (e && typeof e === 'object' && e.message) message = e.message;
            else if (typeof e === 'string') message = e;
            else {
                try { message = JSON.stringify(e); } catch (_) { message = String(e); }
            }
            globalThis.__potError = String(message);
        }
        return null;
    };
    globalThis.__potOutcome = function () {
        let value = globalThis.__potOut;
        if (value !== null && typeof value === 'object' && typeof value.byteLength === 'number') {
            value = Array.from(new Uint8Array(value));
        }
        let encoded;
        try { encoded = JSON.stringify(value === undefined ? null : value); }
        catch (e) { encoded = JSON.stringify(String(value)); }
        return JSON.stringify({ error: globalThis.__potError, value: JSON.parse(encoded) });
    };
})();
"##;

/// `plugins/<type>/<name>` as text, for the settings page.
pub fn folder_text() -> String {
    plugin_root().display().to_string()
}

/// Parses a `needs` value for display in the settings page.
pub fn need_value(config: &Value, key: &str) -> String {
    config
        .get(key)
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default()
}
