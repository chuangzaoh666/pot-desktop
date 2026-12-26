//! Local backup and restore, like the original's Backup page.
//!
//! A backup is a zip file holding `config.json` and `history.json`, the two pieces of
//! state this rebuild keeps (the original also packs its plugins and `history.db`).
//! Backups are written next to the settings in `backups/` so no file dialog is needed.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
}

pub fn dir() -> PathBuf {
    crate::config::base_dir().join("backups")
}

/// Newest first.
pub fn list() -> Vec<Entry> {
    let mut entries = Vec::new();
    if let Ok(read) = fs::read_dir(dir()) {
        for item in read.flatten() {
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("zip") {
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let size = item.metadata().map(|m| m.len()).unwrap_or(0);
            entries.push(Entry { path, name, size });
        }
    }
    entries.sort_by(|a, b| b.name.cmp(&a.name));
    entries
}

/// Writes a new zip and returns its path.
pub fn create() -> Result<PathBuf, String> {
    let folder = dir();
    fs::create_dir_all(&folder).map_err(|e| format!("Cannot create {}: {e}", folder.display()))?;
    // Make sure config.json on disk matches the running settings.
    let cfg = crate::config::Config::load();
    cfg.save();

    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = folder.join(format!("pot-backup-{}.zip", stamp(secs)));
    let file = File::create(&path).map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let config_path = crate::config::Config::path();
    let config_text = fs::read_to_string(&config_path)
        .map_err(|e| format!("Cannot read {}: {e}", config_path.display()))?;
    zip.start_file("config.json", options)
        .map_err(|e| e.to_string())?;
    zip.write_all(config_text.as_bytes())
        .map_err(|e| e.to_string())?;

    let history_path = crate::config::history_path();
    if let Ok(history_text) = fs::read_to_string(&history_path) {
        zip.start_file("history.json", options)
            .map_err(|e| e.to_string())?;
        zip.write_all(history_text.as_bytes())
            .map_err(|e| e.to_string())?;
    }

    // The original packs its plugins too, so a restore brings them back.
    let plugin_root = crate::plugin::plugin_root();
    if plugin_root.exists() {
        add_folder(&mut zip, &plugin_root, "plugins", options)?;
    }

    zip.start_file("README.txt", options)
        .map_err(|e| e.to_string())?;
    zip.write_all(
        b"Pot (Rust rebuild) backup\nconfig.json  - settings\nhistory.json - translation history\nplugins/     - installed plugins\n",
    )
    .map_err(|e| e.to_string())?;

    zip.finish().map_err(|e| e.to_string())?;
    Ok(path)
}

/// Writes every file under `folder` into the zip under `prefix/...`.
fn add_folder(
    zip: &mut ZipWriter<File>,
    folder: &Path,
    prefix: &str,
    options: SimpleFileOptions,
) -> Result<(), String> {
    for item in fs::read_dir(folder).map_err(|e| e.to_string())?.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().to_string();
        let entry_name = format!("{prefix}/{name}");
        if path.is_dir() {
            add_folder(zip, &path, &entry_name, options)?;
        } else if let Ok(bytes) = fs::read(&path) {
            zip.start_file(entry_name, options)
                .map_err(|e| e.to_string())?;
            zip.write_all(&bytes).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Restores `config.json` and `history.json` from a backup and returns the names restored.
pub fn restore(path: &Path) -> Result<Vec<String>, String> {
    let file =
        File::open(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("Not a zip file: {e}"))?;
    let mut restored = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|e| e.to_string())?
            .to_string();
        let lower = name.to_lowercase();
        if lower.starts_with("plugins/") {
            let relative = &name["plugins/".len()..];
            let relative_path = Path::new(relative);
            let unsafe_path = relative.is_empty()
                || relative.contains('\\')
                || relative_path.is_absolute()
                || relative_path.components().any(|component| {
                    matches!(
                        component,
                        std::path::Component::ParentDir
                            | std::path::Component::RootDir
                            | std::path::Component::Prefix(_)
                    )
                });
            if unsafe_path {
                continue;
            }
            let target = crate::plugin::plugin_root().join(relative_path);
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            fs::write(&target, &bytes)
                .map_err(|e| format!("Cannot write {}: {e}", target.display()))?;
            restored.push(name.clone());
            continue;
        }
        let target = if lower.ends_with("config.json") {
            crate::config::Config::path()
        } else if lower.ends_with("history.json") {
            crate::config::history_path()
        } else {
            continue;
        };
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if lower.ends_with("config.json") {
            serde_json::from_slice::<crate::config::Config>(&bytes)
                .map_err(|e| format!("config.json in the backup is not valid: {e}"))?;
        } else {
            serde_json::from_slice::<Vec<crate::config::HistoryEntry>>(&bytes)
                .map_err(|e| format!("history.json in the backup is not valid: {e}"))?;
        }
        if let Some(parent) = target.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&target, &bytes)
            .map_err(|e| format!("Cannot write {}: {e}", target.display()))?;
        restored.push(if lower.ends_with("config.json") {
            "config.json".to_string()
        } else {
            "history.json".to_string()
        });
    }
    if restored.is_empty() {
        return Err("The backup has no config.json or history.json".into());
    }
    if restored.iter().any(|name| name.starts_with("plugins/")) {
        crate::plugin::invalidate_cache();
    }
    Ok(restored)
}

/// `20261115-101500` in UTC.
fn stamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Howard Hinnant's days-to-civil conversion (1970-01-01 is day 0).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}
