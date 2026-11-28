//! HTTP client for a local OpenAI-compatible chat endpoint.

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::json::{extract_json, strip_reasoning};
use crate::{LocalAiError, Result};

pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:11434/v1";
/// Small multilingual instruct model available in Ollama; only a suggestion, the user picks the model.
pub const DEFAULT_MODEL: &str = "qwen2.5:7b-instruct";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalAiConfig {
    /// OpenAI-compatible base URL including `/v1` (Ollama, LM Studio `http://127.0.0.1:1234/v1`,
    /// llama.cpp server `http://127.0.0.1:8080/v1`).
    pub base_url: String,
    pub model: String,
    /// Whole-request timeout for non-streaming calls (local models can be slow).
    pub timeout_secs: u64,
    pub connect_timeout_secs: u64,
    /// Allow non-loopback hosts (e.g. a GPU box in the LAN). Off by default: data stays on this machine.
    pub allow_remote: bool,
    /// Let reasoning models "think" before answering. Off by default (much faster); when off the client
    /// sends `reasoning_effort: "none"` (Ollama) and strips any `<think>` block anyway.
    pub thinking: bool,
    pub temperature: f32,
    /// Language of generated texts (ISO 639-1). Default `de`.
    pub output_language: String,
}

impl Default for LocalAiConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.into(),
            model: DEFAULT_MODEL.into(),
            timeout_secs: 300,
            connect_timeout_secs: 3,
            allow_remote: false,
            thinking: false,
            temperature: 0.4,
            output_language: "de".into(),
        }
    }
}

/// Validates the base URL: http(s), and loopback unless `allow_remote`.
pub fn validate_base_url(raw: &str, allow_remote: bool) -> Result<Url> {
    let mut url = Url::parse(raw.trim()).map_err(|_| LocalAiError::InvalidUrl(raw.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(LocalAiError::InvalidUrl(raw.to_string()));
    }
    let loopback = match url.host() {
        // Only the exact name `localhost`, pinned to 127.0.0.1 below, so DNS can never point us elsewhere.
        Some(url::Host::Domain(d)) => d.trim_end_matches('.').eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => IpAddr::V4(ip).is_loopback(),
        Some(url::Host::Ipv6(ip)) => IpAddr::V6(ip).is_loopback(),
        None => return Err(LocalAiError::InvalidUrl(raw.to_string())),
    };
    if !loopback && !allow_remote {
        return Err(LocalAiError::RemoteNotAllowed(raw.to_string()));
    }
    if loopback && matches!(url.host(), Some(url::Host::Domain(_))) {
        url.set_host(Some("127.0.0.1")).map_err(|_| LocalAiError::InvalidUrl(raw.to_string()))?;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(LocalAiError::InvalidUrl(raw.to_string()));
    }
    // Normalise: no trailing slash, so `join`-free string concatenation works.
    let path = url.path().trim_end_matches('/').to_string();
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

impl Message {
    pub fn system(c: impl Into<String>) -> Self {
        Self {
            role: Role::System,
            content: c.into(),
        }
    }
    pub fn user(c: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: c.into(),
        }
    }
    pub fn assistant(c: impl Into<String>) -> Self {
        Self {
            role: Role::Assistant,
            content: c.into(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ChatOptions {
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    /// Ask the server for a JSON object (`response_format`), where supported.
    pub json: bool,
}

/// Result of [`LocalAi::health`].
#[derive(Debug, Clone, Serialize)]
pub struct Health {
    pub base_url: String,
    pub models: Vec<String>,
    /// Whether the configured model is among `models`.
    pub model_available: bool,
}

/// The client. Cheap to clone.
#[derive(Debug, Clone)]
pub struct LocalAi {
    cfg: LocalAiConfig,
    base: String,
    http: reqwest::Client,
    /// Set after a server rejected our optional fields (`response_format`, `reasoning_effort`).
    plain_requests: std::sync::Arc<AtomicBool>,
}

impl LocalAi {
    pub fn new(cfg: LocalAiConfig) -> Result<Self> {
        let base = validate_base_url(&cfg.base_url, cfg.allow_remote)?
            .to_string()
            .trim_end_matches('/')
            .to_string();
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(cfg.connect_timeout_secs.max(1)))
            // Never follow redirects: a redirect could send prompts to another host.
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .map_err(|e| LocalAiError::InvalidInput(e.to_string()))?;
        Ok(Self {
            cfg,
            base,
            http,
            plain_requests: Default::default(),
        })
    }

    pub fn config(&self) -> &LocalAiConfig {
        &self.cfg
    }

    /// Base URL without the trailing `/v1` (Ollama native API root).
    fn native_root(&self) -> &str {
        self.base.strip_suffix("/v1").unwrap_or(&self.base)
    }

    /// Lists models: `GET /v1/models`, falling back to Ollama's `GET /api/tags`.
    pub async fn list_models(&self) -> Result<Vec<String>> {
        let short = Duration::from_secs(10);
        let url = format!("{}/models", self.base);
        let first = self.http.get(&url).timeout(short).send().await;
        if let Ok(resp) = &first
            && resp.status().is_success()
        {
            let v: Value = first
                .unwrap()
                .json()
                .await
                .map_err(|e| LocalAiError::BadOutput(e.to_string()))?;
            let models = v["data"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|m| m["id"].as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            return Ok(models);
        }
        let tags = format!("{}/api/tags", self.native_root());
        match self.http.get(&tags).timeout(short).send().await {
            Ok(resp) if resp.status().is_success() => {
                let v: Value = resp
                    .json()
                    .await
                    .map_err(|e| LocalAiError::BadOutput(e.to_string()))?;
                Ok(v["models"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|m| m["name"].as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default())
            }
            Ok(resp) => Err(LocalAiError::Http {
                status: resp.status().as_u16(),
                body: resp.text().await.unwrap_or_default(),
            }),
            Err(e) => Err(match first {
                Err(first) => LocalAiError::from_reqwest(first, &self.base),
                Ok(_) => LocalAiError::from_reqwest(e, &self.base),
            }),
        }
    }

    /// Checks that the server answers and whether the configured model is installed.
    pub async fn health(&self) -> Result<Health> {
        let models = self.list_models().await?;
        let model_available = model_matches(&models, &self.cfg.model);
        Ok(Health {
            base_url: self.base.clone(),
            models,
            model_available,
        })
    }

    fn body(&self, messages: &[Message], opts: &ChatOptions, stream: bool) -> Value {
        let mut body = json!({
            "model": self.cfg.model,
            "messages": messages,
            "stream": stream,
            "temperature": opts.temperature.unwrap_or(self.cfg.temperature),
        });
        if let Some(m) = opts.max_tokens {
            body["max_tokens"] = json!(m);
        }
        if !self.plain_requests.load(Ordering::Relaxed) {
            if opts.json {
                body["response_format"] = json!({ "type": "json_object" });
            }
            if !self.cfg.thinking {
                body["reasoning_effort"] = json!("none");
            }
        }
        body
    }

    async fn post_chat(
        &self,
        body: &Value,
        timeout: Option<Duration>,
    ) -> Result<reqwest::Response> {
        let url = format!("{}/chat/completions", self.base);
        let mut req = self.http.post(&url).json(body);
        if let Some(t) = timeout {
            req = req.timeout(t);
        }
        req.send()
            .await
            .map_err(|e| LocalAiError::from_reqwest(e, &self.base))
    }

    async fn check(&self, resp: reqwest::Response) -> Result<reqwest::Response> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let body = resp.text().await.unwrap_or_default();
        let lower = body.to_lowercase();
        if status.as_u16() == 404
            || (lower.contains("model")
                && (lower.contains("not found") || lower.contains("not loaded")))
        {
            return Err(LocalAiError::ModelMissing(self.cfg.model.clone()));
        }
        Err(LocalAiError::Http {
            status: status.as_u16(),
            body,
        })
    }

    /// Sends a request; if the server rejects the optional fields with 400/422, retries once without them.
    async fn send_with_fallback(
        &self,
        messages: &[Message],
        opts: &ChatOptions,
        stream: bool,
    ) -> Result<reqwest::Response> {
        let timeout = (!stream).then(|| Duration::from_secs(self.cfg.timeout_secs.max(1)));
        let body = self.body(messages, opts, stream);
        let resp = self.post_chat(&body, timeout).await?;
        let s = resp.status().as_u16();
        if (s == 400 || s == 422) && !self.plain_requests.load(Ordering::Relaxed) {
            let text = resp.text().await.unwrap_or_default();
            if text.to_lowercase().contains("model") && text.to_lowercase().contains("not found") {
                return Err(LocalAiError::ModelMissing(self.cfg.model.clone()));
            }
            tracing::debug!("local AI rejected optional fields ({s}): {text}; retrying plain");
            self.plain_requests.store(true, Ordering::Relaxed);
            let body = self.body(messages, opts, stream);
            let resp = self.post_chat(&body, timeout).await?;
            return self.check(resp).await;
        }
        self.check(resp).await
    }

    /// One chat completion; returns the assistant text with any `<think>` block removed.
    pub async fn chat(&self, messages: &[Message], opts: &ChatOptions) -> Result<String> {
        let resp = self.send_with_fallback(messages, opts, false).await?;
        let v: Value = resp
            .json()
            .await
            .map_err(|e| LocalAiError::BadOutput(e.to_string()))?;
        let content = v["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| LocalAiError::BadOutput(format!("no content in {v}")))?;
        Ok(strip_reasoning(content).trim().to_string())
    }

    /// Streaming chat (SSE). `on_delta` receives content pieces as they arrive; returns the full text.
    pub async fn chat_stream(
        &self,
        messages: &[Message],
        opts: &ChatOptions,
        mut on_delta: impl FnMut(&str) + Send,
    ) -> Result<String> {
        let resp = self.send_with_fallback(messages, opts, true).await?;
        let mut stream = resp.bytes_stream();
        let mut buf = String::new();
        let mut full = String::new();
        let idle = Duration::from_secs(self.cfg.timeout_secs.max(1));
        loop {
            let next = tokio::time::timeout(idle, stream.next()).await;
            let Some(chunk) = next.map_err(|_| LocalAiError::Timeout)? else {
                break;
            };
            let chunk = chunk.map_err(|e| LocalAiError::from_reqwest(e, &self.base))?;
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buf.find('\n') {
                let line = buf[..pos].trim().to_string();
                buf.drain(..=pos);
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let data = data.trim();
                if data == "[DONE]" {
                    return Ok(strip_reasoning(&full).trim().to_string());
                }
                if let Ok(v) = serde_json::from_str::<Value>(data)
                    && let Some(piece) = v["choices"][0]["delta"]["content"].as_str()
                    && !piece.is_empty()
                {
                    full.push_str(piece);
                    on_delta(piece);
                }
            }
        }
        Ok(strip_reasoning(&full).trim().to_string())
    }

    /// Asks for JSON matching `schema_hint` (described in the prompt), parses it robustly and retries
    /// up to `retries` times, telling the model what was wrong.
    pub async fn chat_json<T: DeserializeOwned>(
        &self,
        system: &str,
        user: &str,
        schema_hint: &str,
        retries: u32,
    ) -> Result<T> {
        let system = format!(
            "{system}\n\nAntworte ausschließlich mit gültigem JSON (kein Markdown, kein Text davor oder danach) \
             in genau dieser Form:\n{schema_hint}"
        );
        let mut messages = vec![Message::system(system), Message::user(user)];
        let opts = ChatOptions {
            json: true,
            ..Default::default()
        };
        let mut last_err = String::new();
        for attempt in 0..=retries {
            let text = self.chat(&messages, &opts).await?;
            match parse_json::<T>(&text) {
                Ok(v) => return Ok(v),
                Err(e) => {
                    tracing::debug!(attempt, "local AI returned unusable JSON: {e}");
                    last_err = format!("{e}; Antwort: {}", truncate(&text, 500));
                    messages.push(Message::assistant(text));
                    messages.push(Message::user(format!(
                        "Das war kein gültiges JSON in der verlangten Form ({e}). Antworte erneut, nur mit dem JSON."
                    )));
                }
            }
        }
        Err(LocalAiError::BadOutput(last_err))
    }
}

/// Extracts, repairs and deserializes JSON from model output.
pub fn parse_json<T: DeserializeOwned>(text: &str) -> std::result::Result<T, String> {
    let candidate = extract_json(text).ok_or_else(|| "kein JSON gefunden".to_string())?;
    serde_json::from_str::<T>(&candidate).map_err(|e| e.to_string())
}

/// Ollama names carry an optional tag (`qwen2.5:7b-instruct`, `llama3` == `llama3:latest`).
fn model_matches(models: &[String], wanted: &str) -> bool {
    let norm = |s: &str| {
        if s.contains(':') {
            s.to_string()
        } else {
            format!("{s}:latest")
        }
    };
    let w = norm(wanted);
    models.iter().any(|m| m == wanted || norm(m) == w)
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_validation() {
        assert!(validate_base_url("http://127.0.0.1:11434/v1", false).is_ok());
        assert!(validate_base_url("http://localhost:1234/v1/", false).is_ok());
        assert!(validate_base_url("http://[::1]:8080/v1", false).is_ok());
        assert!(validate_base_url("http://127.5.0.1/v1", false).is_ok());
        assert!(matches!(
            validate_base_url("http://192.168.1.20:11434/v1", false),
            Err(LocalAiError::RemoteNotAllowed(_))
        ));
        assert!(matches!(
            validate_base_url("https://api.example.com/v1", false),
            Err(LocalAiError::RemoteNotAllowed(_))
        ));
        assert!(validate_base_url("http://192.168.1.20:11434/v1", true).is_ok());
        assert!(validate_base_url("ftp://127.0.0.1/", false).is_err());
        assert!(validate_base_url("http://user:pw@127.0.0.1/", false).is_err());
        assert!(validate_base_url("nonsense", false).is_err());
        // `localhost.evil.com` is not loopback.
        assert!(validate_base_url("http://localhost.evil.com/v1", false).is_err());
        // Subdomains of localhost may resolve anywhere; only the exact name is accepted.
        assert!(validate_base_url("http://evil.localhost/v1", false).is_err());
        // `localhost` is pinned to 127.0.0.1 so DNS cannot redirect it.
        assert_eq!(
            validate_base_url("http://localhost:1234/v1/", false)
                .unwrap()
                .as_str(),
            "http://127.0.0.1:1234/v1"
        );
    }

    #[test]
    fn model_name_matching() {
        let models = vec!["qwen2.5:7b-instruct".to_string(), "llama3:latest".into()];
        assert!(model_matches(&models, "qwen2.5:7b-instruct"));
        assert!(model_matches(&models, "llama3"));
        assert!(!model_matches(&models, "qwen2.5"));
    }

    #[test]
    fn request_body_shape() {
        let ai = LocalAi::new(LocalAiConfig::default()).unwrap();
        let b = ai.body(
            &[Message::user("hi")],
            &ChatOptions {
                json: true,
                max_tokens: Some(10),
                ..Default::default()
            },
            false,
        );
        assert_eq!(b["model"], DEFAULT_MODEL);
        assert_eq!(b["messages"][0]["role"], "user");
        assert_eq!(b["response_format"]["type"], "json_object");
        assert_eq!(b["reasoning_effort"], "none");
        assert_eq!(b["max_tokens"], 10);
        ai.plain_requests.store(true, Ordering::Relaxed);
        let b = ai.body(&[], &ChatOptions::default(), false);
        assert!(b.get("response_format").is_none() && b.get("reasoning_effort").is_none());
    }

    #[tokio::test]
    async fn not_running_is_reported() {
        let ai = LocalAi::new(LocalAiConfig {
            base_url: "http://127.0.0.1:9/v1".into(),
            ..Default::default()
        })
        .unwrap();
        let err = ai.health().await.unwrap_err();
        assert!(matches!(err, LocalAiError::NotRunning { .. }), "{err:?}");
        assert!(err.to_string().starts_with("Lokale KI nicht gefunden"));
    }
}
