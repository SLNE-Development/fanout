//! The Hub login (URL + token) in the operating system's credential store – never in a plain file.
//!
//! `FANOUT_HUB_URL` + `FANOUT_TOKEN` override the stored login (CI, scripts, tests); such a session is
//! never written back.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{Error, Result};

/// Separate entry from the Studio (`de.fanout.studio` / `hub-session`): the Studio holds a human login
/// session, the CLI an agent token.
const SERVICE: &str = "de.fanout.cli";
const ACCOUNT: &str = "hub-session";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub hub_url: String,
    pub token: String,
    /// OAuth logins: refresh token (rotates on every use) and the client it belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// Unix seconds when `token` expires (OAuth access tokens live one hour).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// Came from the environment – do not persist refreshed tokens.
    #[serde(skip)]
    pub from_env: bool,
}

impl Session {
    pub fn new(hub_url: String, token: String) -> Session {
        Session {
            hub_url,
            token,
            refresh_token: None,
            client_id: None,
            expires_at: None,
            from_env: false,
        }
    }

    pub fn kind(&self) -> TokenKind {
        TokenKind::of(&self.token)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenKind {
    /// `fanout_pat_…` – acts like the user in the Studio, no approval gate.
    Human,
    /// `fanout_agt_…` (agent PAT) or `fanout_mcp_…` (OAuth) – risky commands become proposals.
    Agent,
    Unknown,
}

impl TokenKind {
    pub fn of(token: &str) -> TokenKind {
        if token.starts_with("fanout_agt_") || token.starts_with("fanout_mcp_") {
            TokenKind::Agent
        } else if token.starts_with("fanout_pat_") {
            TokenKind::Human
        } else {
            TokenKind::Unknown
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TokenKind::Human => "persönliches Token (Mensch)",
            TokenKind::Agent => "Agent-Token (Freigabe nötig für Riskantes)",
            TokenKind::Unknown => "unbekannte Token-Art",
        }
    }
}

fn entry() -> Result<keyring::Entry> {
    Ok(keyring::Entry::new(SERVICE, ACCOUNT)?)
}

fn keyring_disabled() -> bool {
    std::env::var_os("FANOUT_NO_KEYRING").is_some_and(|v| !v.is_empty() && v != "0")
}

/// The environment session, if `FANOUT_HUB_URL` and `FANOUT_TOKEN` are set.
pub fn from_env() -> Result<Option<Session>> {
    let url = std::env::var("FANOUT_HUB_URL")
        .ok()
        .filter(|v| !v.is_empty());
    let token = std::env::var("FANOUT_TOKEN").ok().filter(|v| !v.is_empty());
    match (url, token) {
        (Some(url), Some(token)) => {
            let mut s = Session::new(normalize_hub_url(&url)?, token);
            s.from_env = true;
            Ok(Some(s))
        }
        _ => Ok(None),
    }
}

/// Environment first, then the credential store. A malformed entry counts as "not logged in".
pub fn load() -> Result<Option<Session>> {
    if let Some(s) = from_env()? {
        return Ok(Some(s));
    }
    if keyring_disabled() {
        return Ok(None);
    }
    match entry()?.get_password() {
        Ok(raw) => Ok(serde_json::from_str(&raw).ok()),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn store(session: &Session) -> Result<()> {
    if session.from_env {
        return Ok(());
    }
    if keyring_disabled() {
        return Err(Error::new(
            "keyring",
            "Der Schlüsselbund ist abgeschaltet (FANOUT_NO_KEYRING).",
        ));
    }
    entry()?.set_password(&serde_json::to_string(session)?)?;
    Ok(())
}

pub fn clear() -> Result<()> {
    if keyring_disabled() {
        return Ok(());
    }
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// `https://` everywhere, plain `http://` only for the local machine. No trailing slash.
pub fn normalize_hub_url(input: &str) -> Result<String> {
    let mut raw = input.trim().to_owned();
    if !raw.contains("://") {
        raw = format!("https://{raw}");
    }
    let url = Url::parse(&raw).map_err(|_| Error::invalid("Ungültige Hub-Adresse."))?;
    match url.scheme() {
        "https" => {}
        "http" => {
            let host = url.host_str().unwrap_or_default();
            if !matches!(host, "localhost" | "127.0.0.1" | "[::1]") {
                return Err(Error::invalid(
                    "http:// ist nur für localhost erlaubt – bitte eine https://-Adresse verwenden.",
                ));
            }
        }
        _ => {
            return Err(Error::invalid(
                "Die Hub-Adresse muss mit https:// beginnen.",
            ));
        }
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(Error::invalid("Ungültige Hub-Adresse."));
    }
    if url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Error::invalid(
            "Die Hub-Adresse darf keine Zugangsdaten, Parameter oder Anker enthalten.",
        ));
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hub_urls() {
        assert_eq!(
            normalize_hub_url("hub.example/").unwrap(),
            "https://hub.example"
        );
        assert_eq!(
            normalize_hub_url("http://localhost:8080/").unwrap(),
            "http://localhost:8080"
        );
        assert!(normalize_hub_url("http://hub.example").is_err());
        assert!(normalize_hub_url("https://u:p@hub.example").is_err());
        assert!(normalize_hub_url("ftp://hub.example").is_err());
    }

    #[test]
    fn token_kinds() {
        assert_eq!(TokenKind::of("fanout_agt_x"), TokenKind::Agent);
        assert_eq!(TokenKind::of("fanout_mcp_x"), TokenKind::Agent);
        assert_eq!(TokenKind::of("fanout_pat_x"), TokenKind::Human);
        assert_eq!(TokenKind::of("abc"), TokenKind::Unknown);
    }
}
