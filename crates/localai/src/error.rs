/// Errors of the local AI client. `Display` is German (shown in the UI); details live in the fields.
#[derive(Debug, thiserror::Error)]
pub enum LocalAiError {
    /// Nothing answers at the configured address.
    #[error(
        "Lokale KI nicht gefunden – Ollama starten oder in den Einstellungen eine Adresse angeben."
    )]
    NotRunning { url: String, detail: String },
    /// The server runs but does not have the model.
    #[error("Das KI-Modell „{0}“ ist nicht installiert. Bitte in Ollama laden (ollama pull {0}).")]
    ModelMissing(String),
    /// The model answered, but not in the expected shape (after all retries).
    #[error("Die lokale KI hat keine brauchbare Antwort geliefert. Bitte erneut versuchen.")]
    BadOutput(String),
    #[error("Die lokale KI hat zu lange gebraucht.")]
    Timeout,
    #[error("Die lokale KI hat einen Fehler gemeldet.")]
    Http { status: u16, body: String },
    #[error("Die Adresse „{0}“ ist ungültig.")]
    InvalidUrl(String),
    /// Non-loopback address without `allow_remote`.
    #[error(
        "Die Adresse „{0}“ liegt nicht auf diesem Rechner. Für einen Rechner im Netzwerk bitte „Entfernte Adresse erlauben“ aktivieren."
    )]
    RemoteNotAllowed(String),
    #[error("Ungültige Eingabe: {0}")]
    InvalidInput(String),
}

impl LocalAiError {
    pub(crate) fn from_reqwest(e: reqwest::Error, url: &str) -> Self {
        if e.is_timeout() {
            LocalAiError::Timeout
        } else if e.is_connect() || e.is_request() {
            LocalAiError::NotRunning {
                url: url.to_string(),
                detail: e.to_string(),
            }
        } else {
            LocalAiError::BadOutput(e.to_string())
        }
    }
}

pub type Result<T, E = LocalAiError> = std::result::Result<T, E>;
