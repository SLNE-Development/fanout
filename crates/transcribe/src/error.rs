use std::path::PathBuf;

/// Errors of this crate. `Display` is German because the messages end up in the Studio UI;
/// technical details stay in the variant fields (for logs and `title` tooltips).
#[derive(Debug, thiserror::Error)]
pub enum TranscribeError {
    #[error("Das Sprachmodell „{0}“ ist noch nicht heruntergeladen.")]
    ModelMissing(String),
    #[error("Unbekanntes Sprachmodell „{0}“.")]
    UnknownModel(String),
    #[error("Das Sprachmodell konnte nicht geladen werden ({path}).")]
    ModelLoad { path: PathBuf, detail: String },
    #[error("Download des Sprachmodells fehlgeschlagen: {0}")]
    Download(String),
    #[error(
        "Die heruntergeladene Datei ist beschädigt (Prüfsumme stimmt nicht). Bitte erneut versuchen."
    )]
    ChecksumMismatch { expected: String, actual: String },
    #[error("ffmpeg wurde nicht gefunden oder konnte nicht gestartet werden.")]
    FfmpegMissing { path: PathBuf, detail: String },
    #[error("Die Audiospur konnte nicht gelesen werden.")]
    Decode(String),
    #[error("Die Datei enthält keine Audiodaten.")]
    NoAudio,
    #[error("Die Spracherkennung ist fehlgeschlagen.")]
    Whisper(String),
    #[error("Abgebrochen.")]
    Cancelled,
    #[error("Dateizugriff fehlgeschlagen: {0}")]
    Io(#[from] std::io::Error),
}

impl From<whisper_rs::WhisperError> for TranscribeError {
    fn from(e: whisper_rs::WhisperError) -> Self {
        TranscribeError::Whisper(e.to_string())
    }
}

pub type Result<T, E = TranscribeError> = std::result::Result<T, E>;
