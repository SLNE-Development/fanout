//! Registers the local `fanout mcp` server in Claude Desktop's `claude_desktop_config.json`.
//!
//! The file belongs to Claude Desktop and may hold other servers and preferences, so the change is a
//! merge: only `mcpServers.<name>` is set, key order and everything else stay as they are. A broken file
//! is never overwritten. Before writing, the old file is copied next to it
//! (`claude_desktop_config.json.<unix-time>.bak`).

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::diff::line_diff;
use crate::ordered::OValue;

/// Name of the server entry in `mcpServers`.
pub const SERVER_NAME: &str = "fanout";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerEntry {
    pub command: String,
    pub args: Vec<String>,
}

impl ServerEntry {
    /// `<cli> mcp`.
    pub fn for_cli(cli: &Path) -> ServerEntry {
        ServerEntry {
            command: cli.to_string_lossy().into_owned(),
            args: vec!["mcp".into()],
        }
    }

    fn to_value(&self) -> OValue {
        let mut v = OValue::object();
        v.set("command", OValue::String(self.command.clone()));
        v.set(
            "args",
            OValue::Array(self.args.iter().cloned().map(OValue::String).collect()),
        );
        v
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallReport {
    pub config_path: PathBuf,
    /// Copy of the previous file; `None` when the file did not exist or nothing changed.
    pub backup_path: Option<PathBuf>,
    /// Line diff of the change (`+`/`-` prefixed); empty when nothing changed.
    pub diff: String,
    pub changed: bool,
    /// The file (and maybe its folder) was created.
    pub created: bool,
    /// Claude Desktop must be restarted to pick the change up.
    pub restart_needed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub config_path: Option<PathBuf>,
    /// The `fanout` entry as currently configured.
    pub entry: Option<ServerEntry>,
}

/// Where Claude Desktop keeps its config on this OS. `FANOUT_CLAUDE_DESKTOP_CONFIG` overrides it.
/// On Windows the Microsoft Store build (virtualised `LocalCache\Roaming`) is preferred when present.
pub fn config_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FANOUT_CLAUDE_DESKTOP_CONFIG").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    const FILE: &str = "claude_desktop_config.json";
    #[cfg(windows)]
    {
        if let Some(local) = dirs::data_local_dir()
            && let Ok(entries) = std::fs::read_dir(local.join("Packages"))
        {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("Claude_") {
                    let dir = e.path().join("LocalCache").join("Roaming").join("Claude");
                    if dir.is_dir() {
                        return Some(dir.join(FILE));
                    }
                }
            }
        }
        dirs::config_dir().map(|d| d.join("Claude").join(FILE))
    }
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir().map(|h| {
            h.join("Library")
                .join("Application Support")
                .join("Claude")
                .join(FILE)
        })
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        dirs::config_dir().map(|d| d.join("Claude").join(FILE))
    }
}

/// The text after merging `entry` into `existing` (`None` = no file yet).
pub fn merge(existing: Option<&str>, name: &str, entry: &ServerEntry) -> io::Result<String> {
    let mut root = match existing.map(str::trim) {
        None | Some("") => OValue::object(),
        Some(raw) => serde_json::from_str::<OValue>(raw).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Die Claude-Desktop-Konfiguration ist kein gültiges JSON ({e}) – bitte zuerst reparieren, sie wird nicht überschrieben."),
            )
        })?,
    };
    if !matches!(root, OValue::Object(_)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Die Claude-Desktop-Konfiguration ist kein JSON-Objekt – sie wird nicht überschrieben.",
        ));
    }
    let servers = root.object_mut("mcpServers").expect("root is an object");
    servers.set(name, entry.to_value());
    let mut out = serde_json::to_string_pretty(&root).map_err(io::Error::other)?;
    out.push('\n');
    Ok(out)
}

/// Reads the configured `fanout` entry.
pub fn status() -> Status {
    let path = config_path();
    let entry = path
        .as_deref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| read_entry(&raw, SERVER_NAME));
    Status {
        config_path: path,
        entry,
    }
}

pub fn read_entry(raw: &str, name: &str) -> Option<ServerEntry> {
    let root: OValue = serde_json::from_str(raw).ok()?;
    let e = root.get("mcpServers")?.get(name)?;
    let command = e.get("command")?.as_str()?.to_owned();
    let args = match e.get("args") {
        Some(OValue::Array(a)) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };
    Some(ServerEntry { command, args })
}

/// Merges the entry into the file at `path`. With `dry_run` nothing is written.
pub fn install_at(path: &Path, entry: &ServerEntry, dry_run: bool) -> io::Result<InstallReport> {
    let existing = match std::fs::read_to_string(path) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let new = merge(existing.as_deref(), SERVER_NAME, entry)?;
    let old = existing.clone().unwrap_or_default();
    let changed = existing.as_deref().map(str::trim_end) != Some(new.trim_end())
        && existing
            .as_deref()
            .and_then(|r| read_entry(r, SERVER_NAME))
            .as_ref()
            != Some(entry);
    let diff = if changed {
        line_diff(&old, &new, 2)
    } else {
        String::new()
    };
    let mut report = InstallReport {
        config_path: path.to_path_buf(),
        backup_path: None,
        diff,
        changed,
        created: existing.is_none(),
        restart_needed: changed,
    };
    if dry_run || !changed {
        return Ok(report);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // Permissions of the original (it may hold other servers' secrets); 0o600 for a new file.
    let perms = std::fs::metadata(path).ok().map(|m| m.permissions());
    if let Some(old_text) = &existing {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "config.json".into());
        let mut backup = path.with_file_name(format!("{file}.{stamp}.bak"));
        let mut n = 1;
        while backup.exists() {
            backup = path.with_file_name(format!("{file}.{stamp}-{n}.bak"));
            n += 1;
        }
        write_private(dir, old_text.as_bytes(), perms.clone(), &backup, false)?;
        report.backup_path = Some(backup);
    }
    write_private(dir, new.as_bytes(), perms, path, true)?;
    Ok(report)
}

/// Writes `data` to a fresh random temp file in `dir` (create_new), applies `perms` (or owner-only on
/// Unix), syncs and moves it to `target` - replacing it only when `replace` is set.
fn write_private(
    dir: &Path,
    data: &[u8],
    perms: Option<std::fs::Permissions>,
    target: &Path,
    replace: bool,
) -> io::Result<()> {
    use std::io::Write;
    let mut tmp = tempfile::Builder::new()
        .prefix(".fanout-")
        .suffix(".tmp")
        .tempfile_in(dir)?;
    #[cfg(unix)]
    let perms = perms.or_else(|| {
        use std::os::unix::fs::PermissionsExt;
        Some(std::fs::Permissions::from_mode(0o600))
    });
    if let Some(p) = perms {
        tmp.as_file().set_permissions(p)?;
    }
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(target).map_err(|e| e.error)?;
    } else {
        tmp.persist_noclobber(target).map_err(|e| e.error)?;
    }
    Ok(())
}

/// [`install_at`] on [`config_path`].
pub fn install(entry: &ServerEntry, dry_run: bool) -> io::Result<InstallReport> {
    let path = config_path().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "Konfigurationsordner von Claude Desktop nicht gefunden.",
        )
    })?;
    install_at(&path, entry, dry_run)
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "fanout.exe"
    } else {
        "fanout"
    }
}

/// Finds the `fanout` CLI: `FANOUT_CLI`, next to the running program (installed together with the
/// Studio or the CLI itself), then `PATH`.
pub fn find_cli() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("FANOUT_CLI").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    if let Ok(me) = std::env::current_exe()
        && let Some(dir) = me.parent()
    {
        let candidate = dir.join(exe_name());
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(exe_name()))
        .find(|c| c.is_file())
}

/// The command that registers the server in Claude Code.
pub fn claude_code_command(cli: Option<&Path>) -> String {
    match cli {
        Some(p) if p.to_string_lossy().contains(' ') => {
            format!("claude mcp add fanout -- \"{}\" mcp", p.display())
        }
        Some(p) => format!("claude mcp add fanout -- {} mcp", p.display()),
        None => "claude mcp add fanout -- fanout mcp".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> ServerEntry {
        ServerEntry {
            command: "/usr/local/bin/fanout".into(),
            args: vec!["mcp".into()],
        }
    }

    #[test]
    fn merge_keeps_other_servers_and_order() {
        let raw = r#"{
  "preferences": {"z": 1, "a": 2},
  "mcpServers": {"other": {"command": "x", "args": []}}
}"#;
        let out = merge(Some(raw), "fanout", &entry()).unwrap();
        let other = out.find("\"other\"").unwrap();
        let fanout = out.find("\"fanout\"").unwrap();
        assert!(other < fanout);
        assert!(out.find("\"z\"").unwrap() < out.find("\"a\"").unwrap());
        assert_eq!(read_entry(&out, "fanout"), Some(entry()));
        assert_eq!(read_entry(&out, "other").unwrap().command, "x");
    }

    #[test]
    fn refuses_broken_json() {
        assert!(merge(Some("{ nope"), "fanout", &entry()).is_err());
        assert!(merge(Some("[1]"), "fanout", &entry()).is_err());
    }

    #[test]
    fn install_creates_backup_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Claude").join("claude_desktop_config.json");
        let first = install_at(&path, &entry(), false).unwrap();
        assert!(first.created && first.changed && first.backup_path.is_none());
        assert!(first.diff.contains("+   \"mcpServers\""));
        let second = install_at(&path, &entry(), false).unwrap();
        assert!(!second.changed && second.diff.is_empty());
        let other = ServerEntry {
            command: "C:\\fanout.exe".into(),
            args: vec!["mcp".into()],
        };
        let third = install_at(&path, &other, false).unwrap();
        assert!(third.changed);
        assert!(third.backup_path.as_ref().unwrap().is_file());
        assert!(third.diff.contains("- ") && third.diff.contains("+ "));
    }

    #[test]
    fn writes_keep_permissions_and_leave_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("claude_desktop_config.json");
        std::fs::write(
            &path,
            r#"{"mcpServers":{"other":{"command":"x","env":{"TOKEN":"secret"}}}}"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let before = std::fs::metadata(&path).unwrap().permissions();
        let r = install_at(&path, &entry(), false).unwrap();
        let backup = r.backup_path.unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions(), before);
        assert_eq!(std::fs::metadata(&backup).unwrap().permissions(), before);
        assert!(std::fs::read_to_string(&backup).unwrap().contains("secret"));
        assert!(std::fs::read_to_string(&path).unwrap().contains("secret"));
        let leftovers = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let fresh = dir.path().join("new.json");
            install_at(&fresh, &entry(), false).unwrap();
            assert_eq!(
                std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn dry_run_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.json");
        let r = install_at(&path, &entry(), true).unwrap();
        assert!(r.changed);
        assert!(!path.exists());
    }

    #[test]
    fn claude_code_command_quotes_spaces() {
        assert_eq!(
            claude_code_command(None),
            "claude mcp add fanout -- fanout mcp"
        );
        assert!(
            claude_code_command(Some(Path::new("C:\\Program Files\\Fanout\\fanout.exe")))
                .contains('"')
        );
    }
}
