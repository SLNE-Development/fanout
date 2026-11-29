//! Settings and shared directories (same app data dir as the Studio, see `fanout_connect::paths`).

use std::path::{Path, PathBuf};

use fanout_connect::{Settings, paths};
use fanout_localai::LocalAiConfig;
use fanout_media::{Ffmpeg, LocateOptions, SourcePolicy};

use crate::error::{Error, Result};

pub fn settings_path() -> Result<PathBuf> {
    paths::settings_file().ok_or_else(|| Error::new("io", "Kein Datenordner für Fanout gefunden."))
}

pub fn load() -> Result<Settings> {
    let p = settings_path()?;
    Settings::load_from(&p).map_err(|e| {
        Error::new(
            "config",
            format!("Einstellungen in {} sind beschädigt: {e}", p.display()),
        )
    })
}

pub fn save(s: &Settings) -> Result<()> {
    Ok(s.save_to(&settings_path()?)?)
}

pub fn data_dir() -> Result<PathBuf> {
    paths::data_dir().ok_or_else(|| Error::new("io", "Kein Datenordner für Fanout gefunden."))
}

pub fn models_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("models"))
}

/// `<cache>/cli`, created on demand. Always allowed for agents.
pub fn cache_dir() -> Result<PathBuf> {
    let d = paths::cli_cache_dir()
        .ok_or_else(|| Error::new("io", "Kein Cache-Ordner für Fanout gefunden."))?;
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

pub fn locate_options(s: &Settings) -> LocateOptions {
    LocateOptions {
        configured: s.ffmpeg_path.clone(),
        data_dir: paths::data_dir(),
    }
}

/// Finds ffmpeg without downloading (`fanout ffmpeg install` downloads).
pub async fn ffmpeg(s: &Settings) -> Result<Ffmpeg> {
    Ok(Ffmpeg::locate(&locate_options(s)).await?)
}

pub fn localai(s: &Settings) -> LocalAiConfig {
    s.localai
        .clone()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// The source policy for agent access: the allowed folders plus the cache dir. With no folder allowed
/// this still contains the cache dir, so it never degrades to "trusted".
pub fn agent_policy(s: &Settings) -> Result<SourcePolicy> {
    let mut roots = s.allowed_folders.clone();
    roots.push(cache_dir()?);
    Ok(SourcePolicy::restricted(roots))
}

/// Human-readable list for messages.
pub fn describe_folders(s: &Settings) -> String {
    if s.allowed_folders.is_empty() {
        "keine".into()
    } else {
        s.allowed_folders
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

pub fn display(p: &Path) -> String {
    fanout_connect::settings::strip_verbatim(p.to_path_buf())
        .display()
        .to_string()
}
