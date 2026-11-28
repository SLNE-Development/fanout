//! Fanout local media engine.
//!
//! - [`ffmpeg`]: locate / version-check / download ffmpeg and ffprobe.
//! - [`probe`]: stream and format information.
//! - [`analysis`]: silence, loudness, energy, onsets + beats, scenes, frames, sharpness, moments.
//! - [`project`]: the Project (edit decision list) shared with Studio and Hub.
//! - [`render`]: Project → file through an ffmpeg filter graph, with platform presets.
//!
//! Everything that runs ffmpeg is async (tokio), accepts an optional [`ProgressFn`] and an
//! optional [`CancellationToken`] (cancelling kills the child process). No network is used
//! except by the explicit ffmpeg download.

pub mod analysis;
pub mod error;
pub mod ffmpeg;
pub mod paths;
pub mod probe;
mod process;
pub mod project;
pub mod render;

pub use error::{MediaError, Result};
pub use ffmpeg::{Ffmpeg, LocateOptions};
pub use paths::SourcePolicy;
pub use probe::{MediaInfo, probe};
pub use process::{CancellationToken, Progress, ProgressFn, Stage};
pub use project::Project;
pub use render::{Preset, RenderOptions, RenderReport, render, render_preview};
