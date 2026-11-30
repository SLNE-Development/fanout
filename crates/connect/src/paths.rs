//! App directories shared by the Studio and the CLI.
//!
//! Tauri resolves `app_data_dir()` as `dirs::data_dir()/<identifier>` and `app_cache_dir()` as
//! `dirs::cache_dir()/<identifier>`; this module does exactly the same so both programs find the same
//! files:
//!
//! | OS      | data                                             | cache                                   |
//! |---------|--------------------------------------------------|-----------------------------------------|
//! | Windows | `%APPDATA%\de.fanout.studio`                     | `%LOCALAPPDATA%\de.fanout.studio`       |
//! | macOS   | `~/Library/Application Support/de.fanout.studio` | `~/Library/Caches/de.fanout.studio`     |
//! | Linux   | `~/.local/share/de.fanout.studio`                | `~/.cache/de.fanout.studio`             |
//!
//! Layout: `<data>/bin` (ffmpeg, see `fanout_media::ffmpeg::bin_dir`), `<data>/models` (whisper models),
//! `<data>/cli.json` (CLI settings), `<cache>/media` (Hub media downloaded by the Studio), `<cache>/cli`
//! (renders, frames, transcripts written by the CLI / MCP server).
//!
//! `FANOUT_DATA_DIR` and `FANOUT_CACHE_DIR` override both (tests, portable setups).

use std::path::PathBuf;

/// The Studio's Tauri bundle identifier (`apps/studio/src-tauri/tauri.conf.json`).
pub const IDENTIFIER: &str = "de.fanout.studio";

fn from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `<data>`: settings, ffmpeg, models.
pub fn data_dir() -> Option<PathBuf> {
    from_env("FANOUT_DATA_DIR").or_else(|| dirs::data_dir().map(|d| d.join(IDENTIFIER)))
}

/// `<cache>`: everything that can be deleted and recreated.
pub fn cache_dir() -> Option<PathBuf> {
    from_env("FANOUT_CACHE_DIR").or_else(|| dirs::cache_dir().map(|d| d.join(IDENTIFIER)))
}

/// `<data>/models` – whisper models.
pub fn models_dir() -> Option<PathBuf> {
    data_dir().map(|d| d.join("models"))
}

/// `<cache>/cli` – output of the CLI and the local MCP server (renders, frames, transcripts, music).
pub fn cli_cache_dir() -> Option<PathBuf> {
    cache_dir().map(|d| d.join("cli"))
}

/// `<data>/cli.json` – CLI settings.
pub fn settings_file() -> Option<PathBuf> {
    data_dir().map(|d| d.join("cli.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirs_end_with_identifier() {
        if std::env::var_os("FANOUT_DATA_DIR").is_none()
            && let Some(d) = data_dir()
        {
            assert!(d.ends_with(IDENTIFIER));
            assert!(models_dir().unwrap().ends_with("models"));
        }
    }
}
