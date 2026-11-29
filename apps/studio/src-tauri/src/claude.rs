//! "Claude verbinden": registers the local `fanout mcp` server in Claude Desktop through the same merge
//! logic as `fanout mcp install-claude-desktop` (crate `fanout-connect`).

use serde::Serialize;

use crate::error::{AppError, AppResult};
use fanout_connect::claude_desktop::{self, InstallReport, ServerEntry};

#[derive(Debug, Serialize)]
pub struct ClaudeSetup {
    /// The `fanout` CLI, if installed (next to the Studio or on PATH).
    pub cli_path: Option<String>,
    /// Where Claude Desktop keeps its config on this computer.
    pub desktop_config_path: Option<String>,
    /// The currently configured `fanout` entry.
    pub desktop_entry: Option<ServerEntry>,
    /// The entry points to the CLI found here.
    pub desktop_up_to_date: bool,
    /// `claude mcp add …` for Claude Code.
    pub claude_code_command: String,
}

#[tauri::command]
pub fn claude_setup_status() -> ClaudeSetup {
    let cli = claude_desktop::find_cli();
    let status = claude_desktop::status();
    let wanted = cli.as_deref().map(ServerEntry::for_cli);
    ClaudeSetup {
        cli_path: cli.as_ref().map(|p| p.display().to_string()),
        desktop_config_path: status.config_path.map(|p| p.display().to_string()),
        desktop_up_to_date: wanted.is_some() && status.entry == wanted,
        desktop_entry: status.entry,
        claude_code_command: claude_desktop::claude_code_command(cli.as_deref()),
    }
}

/// `dry_run` returns the diff without writing; otherwise merges, backs up and writes.
#[tauri::command]
pub fn claude_desktop_install(dry_run: bool) -> AppResult<InstallReport> {
    let cli = claude_desktop::find_cli().ok_or_else(|| {
        AppError::new(
            "cli_missing",
            "Die Fanout-CLI wurde nicht gefunden. Bitte zuerst installieren (Programm „fanout“ im PATH oder neben Fanout Studio).",
        )
    })?;
    claude_desktop::install(&ServerEntry::for_cli(&cli), dry_run).map_err(|e| AppError::new("claude_config", e.to_string()))
}
