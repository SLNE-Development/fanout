//! One error type for the CLI and the MCP server. `Display` is German and meant for the user; `hint`
//! says what to do next.

use std::fmt;

#[derive(Debug, Clone)]
pub struct Error {
    pub message: String,
    pub hint: Option<String>,
    /// HTTP status for Hub errors.
    pub status: Option<u16>,
    /// Stable code (Hub error code, `not_logged_in`, `path_not_allowed`, …).
    pub code: String,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(code: &str, message: impl Into<String>) -> Error {
        Error {
            message: message.into(),
            hint: None,
            status: None,
            code: code.into(),
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Error {
        self.hint = Some(hint.into());
        self
    }

    pub fn invalid(message: impl Into<String>) -> Error {
        Error::new("invalid_input", message)
    }

    pub fn not_logged_in() -> Error {
        Error::new("not_logged_in", "Nicht mit einem Fanout Hub verbunden.")
            .with_hint("Mit `fanout login <hub-adresse>` anmelden (oder FANOUT_HUB_URL und FANOUT_TOKEN setzen).")
    }

    /// Full text including the hint (for MCP tool results).
    pub fn full(&self) -> String {
        match &self.hint {
            Some(h) => format!("{} {}", self.message, h),
            None => self.message.clone(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::new("io", format!("Dateifehler: {e}"))
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::new("json", format!("Ungültiges JSON: {e}"))
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        let message = if e.is_timeout() {
            "Zeitüberschreitung – der Hub antwortet nicht.".to_owned()
        } else if e.is_connect() {
            "Hub nicht erreichbar. Adresse und Netzwerk prüfen.".to_owned()
        } else if e.is_decode() {
            "Antwort des Hubs konnte nicht gelesen werden.".to_owned()
        } else {
            format!("Verbindung zum Hub fehlgeschlagen: {e}")
        };
        Error::new("network", message)
    }
}

impl From<keyring::Error> for Error {
    fn from(e: keyring::Error) -> Self {
        Error::new(
            "keyring",
            format!("Schlüsselbund des Systems nicht verfügbar: {e}"),
        )
    }
}

impl From<fanout_media::MediaError> for Error {
    fn from(e: fanout_media::MediaError) -> Self {
        let code = e.code();
        let err = Error::new(code, format!("Medienfehler: {e}"));
        match code {
            "ffmpeg_not_found" | "ffmpeg_too_old" => {
                err.with_hint("ffmpeg mit `fanout ffmpeg install` einrichten.")
            }
            _ => err,
        }
    }
}

impl From<fanout_transcribe::TranscribeError> for Error {
    fn from(e: fanout_transcribe::TranscribeError) -> Self {
        Error::new("transcribe", format!("Transkription fehlgeschlagen: {e}"))
    }
}

impl From<fanout_localai::LocalAiError> for Error {
    fn from(e: fanout_localai::LocalAiError) -> Self {
        // Display is already the German UI message.
        let err = Error::new("localai", e.to_string());
        match e {
            fanout_localai::LocalAiError::NotRunning { .. } => {
                err.with_hint("Ollama starten (`ollama serve`) oder die Adresse mit `fanout config localai --url …` setzen.")
            }
            _ => err,
        }
    }
}

impl From<fanout_synth::Error> for Error {
    fn from(e: fanout_synth::Error) -> Self {
        Error::new("synth", format!("Musik: {e}"))
    }
}
