use serde::Serialize;
use serde_json::Value;

/// Error returned to the frontend. It mirrors the Hub's `{ code, message }` error shape so the UI can treat
/// Hub errors and local errors (network, file system, keyring) the same way. `message` is German.
#[derive(Debug, Serialize)]
pub struct AppError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// Technical detail for a tooltip or the log (English, may be long). Never shown as the main text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_owned(), message: message.into(), status: None, detail: None }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn no_session() -> Self {
        Self { code: "unauthenticated".into(), message: "Nicht angemeldet – bitte erneut mit dem Hub verbinden.".into(), status: Some(401), detail: None }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_input", message)
    }

    /// Builds an error from a non-2xx Hub response body (`{ "error": { "code", "message" } }`).
    pub fn from_hub(status: u16, body: &Value) -> Self {
        let error = body.get("error");
        let code = error.and_then(|e| e.get("code")).and_then(Value::as_str).unwrap_or("http");
        let message = error
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Der Hub hat mit Status {status} geantwortet."));
        Self { code: code.to_owned(), message, status: Some(status), detail: None }
    }
}

impl From<reqwest::Error> for AppError {
    fn from(err: reqwest::Error) -> Self {
        let message = if err.is_timeout() {
            "Zeitüberschreitung – der Hub antwortet nicht.".to_owned()
        } else if err.is_connect() {
            "Hub nicht erreichbar. Adresse und Netzwerk prüfen.".to_owned()
        } else if err.is_decode() {
            "Antwort des Hubs konnte nicht gelesen werden.".to_owned()
        } else {
            format!("Verbindung zum Hub fehlgeschlagen: {err}")
        };
        Self::new("network", message)
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        Self::new("io", format!("Dateifehler: {err}"))
    }
}

impl From<keyring::Error> for AppError {
    fn from(err: keyring::Error) -> Self {
        Self::new("keyring", format!("Schlüsselbund nicht verfügbar: {err}"))
    }
}

impl From<tauri::Error> for AppError {
    fn from(err: tauri::Error) -> Self {
        Self::new("internal", format!("Interner Fehler: {err}"))
    }
}
