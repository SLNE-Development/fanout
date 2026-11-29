//! "Claude verbinden": registers the local `fanout mcp` server in Claude Desktop through the same merge
//! logic as `fanout mcp install-claude-desktop` (crate `fanout-connect`).
//!
//! The `fanout` CLI ships with the Studio as a Tauri sidecar (`bundle.externalBin`), installed as `fanout-cli`
//! next to the Studio executable (not `fanout`, which would clash with cargo's own binary in `target/`), so setting up Claude Desktop works without a separate install. `FANOUT_CLI` overrides
//! it; a CLI on `PATH` is the fallback (dev builds only have an empty placeholder sidecar).

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{AppError, AppResult};
use fanout_connect::claude_desktop::{self, InstallReport, ServerEntry};

/// The CLI on PATH.
const EXE: &str = if cfg!(windows) {
    "fanout.exe"
} else {
    "fanout"
};
/// The bundled sidecar.
const SIDECAR: &str = if cfg!(windows) {
    "fanout-cli.exe"
} else {
    "fanout-cli"
};

#[derive(Debug, Serialize)]
pub struct ClaudeSetup {
    /// The `fanout` CLI that Claude will start.
    pub cli_path: Option<String>,
    /// The CLI is the copy shipped with Fanout Studio.
    pub cli_bundled: bool,
    /// Where Claude Desktop keeps its config on this computer.
    pub desktop_config_path: Option<String>,
    /// The currently configured `fanout` entry.
    pub desktop_entry: Option<ServerEntry>,
    /// The entry points to the CLI found here.
    pub desktop_up_to_date: bool,
    /// `claude mcp add …` for Claude Code.
    pub claude_code_command: String,
}

/// A real program (the dev placeholder sidecar is an empty file).
fn usable(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// The bundled sidecar next to the Studio executable.
fn bundled_cli() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join(SIDECAR);
    usable(&candidate).then_some(candidate)
}

/// `FANOUT_CLI`, else the bundled sidecar, else `fanout` on `PATH`; with whether it is the bundled copy.
fn find_cli() -> Option<(PathBuf, bool)> {
    if std::env::var_os("FANOUT_CLI").is_some_and(|v| !v.is_empty()) {
        return claude_desktop::find_cli()
            .filter(|p| usable(p))
            .map(|p| (p, false));
    }
    if let Some(p) = bundled_cli() {
        return Some((p, true));
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(EXE))
        .find(|c| usable(c))
        .map(|p| (p, false))
}

#[tauri::command]
pub fn claude_setup_status() -> ClaudeSetup {
    let cli = find_cli();
    let status = claude_desktop::status();
    let wanted = cli.as_ref().map(|(p, _)| ServerEntry::for_cli(p));
    ClaudeSetup {
        cli_path: cli.as_ref().map(|(p, _)| p.display().to_string()),
        cli_bundled: cli.as_ref().is_some_and(|(_, bundled)| *bundled),
        desktop_config_path: status.config_path.map(|p| p.display().to_string()),
        desktop_up_to_date: wanted.is_some() && status.entry == wanted,
        desktop_entry: status.entry,
        claude_code_command: claude_desktop::claude_code_command(
            cli.as_ref().map(|(p, _)| p.as_path()),
        ),
    }
}

/// `dry_run` returns the diff without writing; otherwise merges, backs up and writes.
#[tauri::command]
pub fn claude_desktop_install(dry_run: bool) -> AppResult<InstallReport> {
    let (cli, _) = find_cli().ok_or_else(|| {
        AppError::new(
            "cli_missing",
            "Die Fanout-CLI wurde nicht gefunden. Bitte Fanout Studio neu installieren oder das Programm „fanout“ in den PATH legen.",
        )
    })?;
    claude_desktop::install(&ServerEntry::for_cli(&cli), dry_run)
        .map_err(|e| AppError::new("claude_config", e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_placeholder_is_not_a_cli() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(EXE);
        std::fs::write(&p, b"").unwrap();
        assert!(!usable(&p));
        std::fs::write(&p, b"MZ").unwrap();
        assert!(usable(&p));
        assert!(!usable(dir.path()));
    }
}
