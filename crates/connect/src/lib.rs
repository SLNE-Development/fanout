//! Shared glue between the `fanout` CLI and Fanout Studio.
//!
//! * [`paths`] – the app data and cache directories. They are the Studio's Tauri directories
//!   (`dirs::data_dir()` / `dirs::cache_dir()` joined with the bundle identifier `de.fanout.studio`), so
//!   the CLI and the Studio share ffmpeg, whisper models and downloaded media.
//! * [`settings`] – the CLI settings file (allowed folders for agents, ffmpeg path, local AI endpoint).
//! * [`upload`] – chunked, resumable uploads to the Hub (upload sessions, retries, fallback to one request).
//! * [`claude_desktop`] – adds the local `fanout mcp` server to Claude Desktop's config (merge, backup,
//!   diff). Used by `fanout mcp install-claude-desktop` and the Studio's "Für Claude Desktop einrichten".

pub mod claude_desktop;
pub mod diff;
pub mod ordered;
pub mod paths;
pub mod settings;
pub mod upload;

pub use claude_desktop::{InstallReport, ServerEntry};
pub use settings::Settings;
