//! Local speech-to-text for Fanout.
//!
//! * [`model`] – catalogue of whisper.cpp models, download with pinned SHA-256 (resumable).
//! * [`engine`] – [`Transcriber`]: 16 kHz mono f32 PCM → [`Transcript`] with word timestamps.
//! * [`audio`] – decode any media file to PCM through an `ffmpeg` binary.
//! * [`export`] – SRT, WebVTT, ASS (styled, karaoke variants).
//! * [`filler`] – filler words and pauses → cut suggestions.
//!
//! Everything runs locally; the only network access is the model download from Hugging Face.

pub mod audio;
pub mod engine;
mod error;
pub mod export;
pub mod filler;
pub mod model;
pub mod transcript;

pub use audio::{decode_with_ffmpeg, pcm_from_wav};
pub use engine::{
    CancelToken, Language, ProgressFn, SAMPLE_RATE, TranscribeOptions, Transcriber,
    transcribe_blocking,
};
pub use error::{Result, TranscribeError};
pub use export::{
    Color, CueOptions, KaraokeMode, Position, SubtitleStyle, build_cues, to_ass, to_srt, to_vtt,
};
pub use filler::{Confidence, CutKind, CutOptions, CutSuggestion, suggest_cuts};
pub use model::{
    DownloadProgress, ModelInfo, ModelStatus, WhisperModel, download_model, list_models,
    verify_model,
};
pub use transcript::{Segment, Transcript, Word};
