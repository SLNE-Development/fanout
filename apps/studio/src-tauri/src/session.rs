//! Hub session (URL + bearer token), persisted in the operating system's credential store.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{AppError, AppResult};

const SERVICE: &str = "de.fanout.studio";
const ACCOUNT: &str = "hub-session";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub hub_url: String,
    pub token: String,
}

fn entry() -> AppResult<keyring::Entry> {
    Ok(keyring::Entry::new(SERVICE, ACCOUNT)?)
}

/// Reads the stored session. A malformed entry counts as "no session".
pub fn load() -> AppResult<Option<Session>> {
    match entry()?.get_password() {
        Ok(raw) => Ok(serde_json::from_str(&raw).ok()),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(err.into()),
    }
}

pub fn store(session: &Session) -> AppResult<()> {
    let raw = serde_json::to_string(session).map_err(|e| AppError::new("internal", e.to_string()))?;
    entry()?.set_password(&raw)?;
    Ok(())
}

pub fn clear() -> AppResult<()> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(err) => Err(err.into()),
    }
}

/// Validates a Hub address: `https://` everywhere, plain `http://` only for the local machine.
/// Returns the normalised base URL without trailing slash.
pub fn normalize_hub_url(input: &str) -> AppResult<String> {
    let url = Url::parse(input.trim()).map_err(|_| AppError::new("invalid_url", "Ungültige Hub-Adresse."))?;
    match url.scheme() {
        "https" => {}
        "http" => {
            let host = url.host_str().unwrap_or_default();
            if !matches!(host, "localhost" | "127.0.0.1" | "[::1]") {
                return Err(AppError::new(
                    "invalid_url",
                    "http:// ist nur für localhost erlaubt – bitte eine https://-Adresse verwenden.",
                ));
            }
        }
        _ => return Err(AppError::new("invalid_url", "Die Hub-Adresse muss mit https:// beginnen.")),
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(AppError::new("invalid_url", "Ungültige Hub-Adresse."));
    }
    if url.query().is_some() || url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::new("invalid_url", "Die Hub-Adresse darf keine Zugangsdaten, Parameter oder Anker enthalten."));
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

#[cfg(test)]
mod tests {
    use super::normalize_hub_url;

    #[test]
    fn accepts_https_and_local_http() {
        assert_eq!(normalize_hub_url("https://hub.example/").unwrap(), "https://hub.example");
        assert_eq!(normalize_hub_url("http://localhost:8080").unwrap(), "http://localhost:8080");
        assert_eq!(normalize_hub_url("http://127.0.0.1:8080/").unwrap(), "http://127.0.0.1:8080");
    }

    #[test]
    fn rejects_remote_http_and_garbage() {
        assert!(normalize_hub_url("http://hub.example").is_err());
        assert!(normalize_hub_url("ftp://hub.example").is_err());
        assert!(normalize_hub_url("hub.example").is_err());
        assert!(normalize_hub_url("https://user:pw@hub.example").is_err());
    }
}
