//! CLI settings (`<data>/cli.json`). Everything has a default, unknown fields are kept out.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Folders the local MCP server (and agents in general) may read media from and write results to.
    /// Empty = none; the Fanout cache dir is always allowed.
    pub allowed_folders: Vec<PathBuf>,
    /// ffmpeg binary or folder; `None` = `<data>/bin`, then `PATH`.
    pub ffmpeg_path: Option<PathBuf>,
    /// `fanout_localai::LocalAiConfig` as JSON (kept opaque here so this crate stays tiny).
    pub localai: Option<Value>,
    /// Default whisper model id (`base`, `small`, `medium`, `large-v3-turbo`).
    pub whisper_model: Option<String>,
}

impl Settings {
    /// Reads the file; a missing file gives the defaults, a broken file an error.
    pub fn load_from(path: &Path) -> io::Result<Settings> {
        match std::fs::read_to_string(path) {
            Ok(raw) => serde_json::from_str(&raw)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(e),
        }
    }

    /// Writes the file atomically (temp file + rename).
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        use std::io::Write;
        let dir = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let raw = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        let mut tmp = tempfile::Builder::new()
            .prefix(".cli-")
            .suffix(".tmp")
            .tempfile_in(dir)?;
        tmp.write_all(raw.as_bytes())?;
        tmp.write_all(b"\n")?;
        tmp.as_file().sync_all()?;
        tmp.persist(path).map_err(|e| e.error)?;
        Ok(())
    }

    /// Adds a folder (canonicalised, must exist). Returns false if it was already allowed.
    pub fn allow_folder(&mut self, folder: &Path) -> io::Result<bool> {
        let real = std::fs::canonicalize(folder)?;
        if !real.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a directory",
            ));
        }
        let real = strip_verbatim(real);
        if self.allowed_folders.iter().any(|f| f == &real) {
            return Ok(false);
        }
        self.allowed_folders.push(real);
        Ok(true)
    }

    /// Removes a folder (compared canonicalised when it still exists). Returns false if it was not listed.
    pub fn disallow_folder(&mut self, folder: &Path) -> bool {
        let wanted = std::fs::canonicalize(folder)
            .map(strip_verbatim)
            .unwrap_or_else(|_| folder.to_path_buf());
        let before = self.allowed_folders.len();
        self.allowed_folders.retain(|f| f != &wanted && f != folder);
        before != self.allowed_folders.len()
    }
}

/// `\\?\C:\x` → `C:\x` for display and config files (canonicalize adds the prefix on Windows).
pub fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\")
        && !rest.starts_with("UNC\\")
    {
        return PathBuf::from(rest);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cli.json");
        let mut s = Settings::load_from(&file).unwrap();
        assert!(s.allowed_folders.is_empty());
        assert!(s.allow_folder(dir.path()).unwrap());
        assert!(!s.allow_folder(dir.path()).unwrap());
        s.save_to(&file).unwrap();
        let back = Settings::load_from(&file).unwrap();
        assert_eq!(back, s);
        let mut back = back;
        assert!(back.disallow_folder(dir.path()));
        assert!(back.allowed_folders.is_empty());
    }

    #[test]
    fn missing_folder_is_an_error() {
        let mut s = Settings::default();
        assert!(s.allow_folder(Path::new("/does/not/exist/fanout")).is_err());
    }
}
