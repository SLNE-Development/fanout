//! `fanout login` via the browser: the Hub is an OAuth 2.1 authorization server (docs/api.md, "OAuth 2.1
//! for MCP connectors"). The CLI registers itself as a public client with a loopback redirect
//! (`http://127.0.0.1:<port>/callback`), opens the consent page, receives the code on the loopback
//! listener and exchanges it with PKCE (S256). The issued token is an **agent token** bound to the user,
//! so the approval gate applies to everything the CLI and `fanout mcp` do.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

use crate::error::{Error, Result};
use crate::hub::http_client;
use crate::session::Session;

#[derive(Debug, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct Metadata {
    authorization_endpoint: String,
    token_endpoint: String,
    #[serde(default)]
    registration_endpoint: Option<String>,
}

fn random_b64(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf)
        .map_err(|e| Error::new("internal", format!("Zufallszahlen nicht verfügbar: {e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// PKCE S256 challenge for a verifier.
pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

const PAGE_OK: &str = "<!doctype html><html lang=de><meta charset=utf-8><title>Fanout</title>\
<body style=\"font-family:system-ui;max-width:32rem;margin:4rem auto\"><h1>Angemeldet</h1>\
<p>Die Fanout-CLI ist jetzt verbunden. Du kannst dieses Fenster schließen.</p></body></html>";
const PAGE_ERR: &str = "<!doctype html><html lang=de><meta charset=utf-8><title>Fanout</title>\
<body style=\"font-family:system-ui;max-width:32rem;margin:4rem auto\"><h1>Anmeldung abgebrochen</h1>\
<p>Zurück ins Terminal – dort steht, was passiert ist.</p></body></html>";

/// Waits for one `GET /callback?...` on the listener and returns its query parameters.
async fn wait_for_callback(listener: TcpListener) -> Result<Vec<(String, String)>> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let mut len = 0;
        // Read until the end of the request line/headers (or the buffer is full).
        while len < buf.len() {
            let n = stream.read(&mut buf[len..]).await?;
            if n == 0 {
                break;
            }
            len += n;
            if buf[..len].windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let head = String::from_utf8_lossy(&buf[..len]);
        let target = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("/");
        let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
            continue;
        };
        if url.path() != "/callback" {
            let _ = stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            continue;
        }
        let params: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let ok = params.iter().any(|(k, _)| k == "code");
        let page = if ok { PAGE_OK } else { PAGE_ERR };
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        let _ = stream.shutdown().await;
        return Ok(params);
    }
}

/// Validates an endpoint from the Hub's OAuth metadata: an absolute URL with the same origin (scheme,
/// host, port) as the normalised `hub_url`, which itself is https or loopback http. Anything else could
/// send the browser, the code or the PKCE verifier to another host.
pub fn endpoint_on_hub(hub_url: &str, endpoint: &str) -> Result<Url> {
    let bad = || {
        Error::new(
            "oauth",
            format!(
                "Der Hub nennt eine fremde Anmeldeadresse ({endpoint}) – Anmeldung abgebrochen."
            ),
        )
    };
    let hub = Url::parse(&crate::session::normalize_hub_url(hub_url)?).map_err(|_| bad())?;
    let url = Url::parse(endpoint).map_err(|_| bad())?;
    let secure = url.scheme() == "https"
        || (url.scheme() == "http"
            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")));
    if !secure
        || url.origin() != hub.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(bad());
    }
    Ok(url)
}

/// Runs the browser login against `hub_url` (already normalised). `open_browser` = false only prints
/// the URL. Returns the new session (not stored yet).
pub async fn browser_login(
    hub_url: &str,
    open_browser: bool,
    client_name: &str,
) -> Result<Session> {
    let http = http_client()?;
    let meta: Metadata = {
        let resp = http
            .get(format!("{hub_url}/.well-known/oauth-authorization-server"))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(Error::new("oauth", "Dieser Hub unterstützt keine Browser-Anmeldung.")
                .with_hint("Ein Agent-Token in Fanout Studio (Einstellungen → Claude verbinden) anlegen und `fanout login <hub> --token` verwenden."));
        }
        resp.json().await?
    };
    // Every endpoint must be on the Hub itself (same origin, https or loopback http).
    let authorization_endpoint = endpoint_on_hub(hub_url, &meta.authorization_endpoint)?;
    let token_endpoint = endpoint_on_hub(hub_url, &meta.token_endpoint)?;
    let registration = endpoint_on_hub(
        hub_url,
        meta.registration_endpoint
            .as_deref()
            .unwrap_or(&format!("{hub_url}/oauth2/register")),
    )?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let reg = http
        .post(registration)
        .json(&json!({ "client_name": client_name, "redirect_uris": [redirect_uri] }))
        .send()
        .await?;
    if !reg.status().is_success() {
        return Err(Error::new(
            "oauth",
            format!(
                "Registrierung beim Hub fehlgeschlagen (Status {}).",
                reg.status().as_u16()
            ),
        ));
    }
    let reg: Value = reg.json().await?;
    let client_id = reg["client_id"]
        .as_str()
        .ok_or_else(|| Error::new("oauth", "Der Hub hat keine Client-ID geliefert."))?
        .to_owned();

    let verifier = random_b64(48)?;
    let state = random_b64(24)?;
    let mut auth = authorization_endpoint;
    auth.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("code_challenge", &pkce_challenge(&verifier))
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state)
        .append_pair("scope", "fanout")
        .append_pair("resource", &format!("{hub_url}/mcp"));

    eprintln!("Im Browser bei Fanout anmelden und den Zugriff erlauben:\n  {auth}\n");
    if open_browser && open::that_detached(auth.as_str()).is_err() {
        eprintln!("(Browser konnte nicht geöffnet werden – Adresse bitte selbst öffnen.)");
    }
    eprintln!("Warte auf die Bestätigung im Browser … (Abbrechen mit Strg+C)");

    let params = tokio::time::timeout(Duration::from_secs(600), wait_for_callback(listener))
        .await
        .map_err(|_| {
            Error::new(
                "oauth",
                "Keine Bestätigung im Browser innerhalb von 10 Minuten.",
            )
        })??;
    let get = |k: &str| {
        params
            .iter()
            .find(|(pk, _)| pk == k)
            .map(|(_, v)| v.clone())
    };
    if get("state").as_deref() != Some(state.as_str()) {
        return Err(Error::new(
            "oauth",
            "Die Antwort aus dem Browser passt nicht zu dieser Anmeldung (state).",
        ));
    }
    if let Some(err) = get("error") {
        return Err(Error::new(
            "oauth",
            if err == "access_denied" {
                "Zugriff im Browser abgelehnt.".to_owned()
            } else {
                format!("Anmeldung fehlgeschlagen: {err}")
            },
        ));
    }
    let code = get("code").ok_or_else(|| Error::new("oauth", "Keine Bestätigung erhalten."))?;

    let resp = http
        .post(token_endpoint)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("client_id", client_id.as_str()),
            ("code_verifier", verifier.as_str()),
        ])
        .send()
        .await?;
    if !resp.status().is_success() {
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        let detail = body["error"].as_str().unwrap_or("unbekannt");
        return Err(Error::new(
            "oauth",
            format!("Token-Austausch fehlgeschlagen ({detail})."),
        ));
    }
    let t: TokenResponse = resp.json().await?;
    let mut s = Session::new(hub_url.to_owned(), t.access_token);
    s.refresh_token = t.refresh_token;
    s.client_id = Some(client_id);
    s.expires_at = t.expires_in.map(|e| chrono::Utc::now().timestamp() + e);
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_must_be_on_the_hub() {
        let hub = "https://hub.example";
        assert!(endpoint_on_hub(hub, "https://hub.example/oauth2/authorize").is_ok());
        assert!(
            endpoint_on_hub(
                "http://127.0.0.1:8080",
                "http://127.0.0.1:8080/oauth2/token"
            )
            .is_ok()
        );
        for bad in [
            "https://evil.example/oauth2/authorize",
            "http://hub.example/oauth2/authorize",
            "https://hub.example:444/oauth2/authorize",
            "https://hub.example.evil.example/x",
            "https://user@hub.example/x",
            "/oauth2/authorize",
            "javascript:alert(1)",
            "file:///etc/passwd",
        ] {
            assert!(endpoint_on_hub(hub, bad).is_err(), "{bad}");
        }
        assert!(endpoint_on_hub("http://127.0.0.1:8080", "http://127.0.0.1:9999/x").is_err());
        assert!(endpoint_on_hub("http://127.0.0.1:8080", "http://localhost:8080/x").is_err());
    }

    #[test]
    fn pkce_matches_rfc7636_example() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
