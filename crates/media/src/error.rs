//! Error type shared by every module of the crate.
//!
//! Variants are stable, English and machine-readable; the Studio maps them to German UI copy.

use std::path::PathBuf;

use crate::project::ValidationError;

pub type Result<T, E = MediaError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    /// Neither the configured path, `<data_dir>/bin` nor `PATH` contains a usable ffmpeg/ffprobe.
    #[error("ffmpeg not found (searched: {searched:?})")]
    FfmpegNotFound { searched: Vec<PathBuf> },
    /// The located ffmpeg is older than the minimum supported version.
    #[error("ffmpeg {found} is too old, {required} or newer is required")]
    FfmpegTooOld { found: String, required: String },
    /// There is no pinned download for the current platform; ffmpeg must be installed on `PATH`.
    #[error("no pinned ffmpeg download for platform {platform}; install ffmpeg and put it on PATH")]
    UnsupportedPlatform { platform: String },
    #[error("download failed: {0}")]
    Download(String),
    #[error("checksum mismatch for {file}: expected {expected}, got {actual}")]
    ChecksumMismatch {
        file: String,
        expected: String,
        actual: String,
    },
    #[error("archive error: {0}")]
    Archive(String),
    /// ffmpeg/ffprobe exited with an error. `stderr_tail` holds the last lines of its log.
    #[error("{program} failed (exit code {code:?}): {stderr_tail}")]
    ProcessFailed {
        program: String,
        code: Option<i32>,
        stderr_tail: String,
    },
    #[error("operation cancelled")]
    Cancelled,
    #[error("could not parse {what}: {detail}")]
    Parse { what: &'static str, detail: String },
    #[error("project is invalid: {} problem(s)", .0.len())]
    InvalidProject(Vec<ValidationError>),
    /// A clip refers to an asset or media id that the caller did not resolve to a local path.
    #[error("source is not a local file: {0}")]
    UnresolvedSource(String),
    #[error("source has no video stream: {0}")]
    NoVideoStream(PathBuf),
    #[error("source has no audio stream: {0}")]
    NoAudioStream(PathBuf),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl MediaError {
    /// Short stable code (snake_case) for front-ends that map errors to UI copy.
    pub fn code(&self) -> &'static str {
        match self {
            MediaError::FfmpegNotFound { .. } => "ffmpeg_not_found",
            MediaError::FfmpegTooOld { .. } => "ffmpeg_too_old",
            MediaError::UnsupportedPlatform { .. } => "unsupported_platform",
            MediaError::Download(_) => "download_failed",
            MediaError::ChecksumMismatch { .. } => "checksum_mismatch",
            MediaError::Archive(_) => "archive_error",
            MediaError::ProcessFailed { .. } => "process_failed",
            MediaError::Cancelled => "cancelled",
            MediaError::Parse { .. } => "parse_error",
            MediaError::InvalidProject(_) => "invalid_project",
            MediaError::UnresolvedSource(_) => "unresolved_source",
            MediaError::NoVideoStream(_) => "no_video_stream",
            MediaError::NoAudioStream(_) => "no_audio_stream",
            MediaError::Io(_) => "io_error",
        }
    }
}
