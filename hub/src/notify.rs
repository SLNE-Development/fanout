//! Discord and Slack notifications through incoming webhooks.
//!
//! [`emit`] queues one `notification_log` row per active webhook subscribed to the event and makes sure a
//! `notify` job runs; the job ([`deliver_due`]) sends them with a short timeout and retries with backoff.
//! Webhook URLs are secrets: they are stored encrypted, never logged and never part of an error message.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// Events a webhook can subscribe to: key and German label.
pub const EVENTS: &[(&str, &str)] = &[
    ("post_published", "Post veröffentlicht"),
    ("post_failed", "Veröffentlichung fehlgeschlagen"),
    ("review_requested", "Post zur Freigabe eingereicht"),
    ("proposal_created", "Vorschlag eines Agenten wartet auf Freigabe"),
    ("reminder", "Erinnerung an einen Termin"),
    ("manual_task", "Jetzt von Hand posten (YouTube-Community-Post)"),
    ("abtest_finished", "Titel-/Thumbnail-Test beendet"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    PostPublished,
    PostFailed,
    ReviewRequested,
    ProposalCreated,
    Reminder,
    ManualTask,
    AbTestFinished,
}

impl Event {
    pub fn as_str(self) -> &'static str {
        match self {
            Event::PostPublished => "post_published",
            Event::PostFailed => "post_failed",
            Event::ReviewRequested => "review_requested",
            Event::ProposalCreated => "proposal_created",
            Event::Reminder => "reminder",
            Event::ManualTask => "manual_task",
            Event::AbTestFinished => "abtest_finished",
        }
    }

    fn color(self) -> u32 {
        match self {
            Event::PostPublished => 0x2e_a0_43,
            Event::PostFailed => 0xd1_24_2f,
            Event::ReviewRequested | Event::ProposalCreated => 0xbf_87_00,
            Event::Reminder | Event::ManualTask => 0x09_69_da,
            Event::AbTestFinished => 0x2e_a0_43,
        }
    }
}

pub fn is_event(key: &str) -> bool {
    EVENTS.iter().any(|(k, _)| *k == key)
}

/// What a notification says. Rendered per service (Discord embed, Slack mrkdwn).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Message {
    pub title: String,
    pub text: String,
    pub url: Option<String>,
    /// Short label/value pairs ("Kanal" → "@fanout").
    #[serde(default)]
    pub fields: Vec<(String, String)>,
    /// Event colour (Discord only).
    #[serde(default)]
    pub color: u32,
}

const MAX_ATTEMPTS: i32 = 5;
const BATCH: i64 = 20;
const SEND_TIMEOUT: StdDuration = StdDuration::from_secs(10);

static ALLOW_LOOPBACK: AtomicBool = AtomicBool::new(false);

/// Lets webhooks point at `http://127.0.0.1:<port>` – only for integration tests with a local receiver.
#[doc(hidden)]
pub fn allow_loopback_webhooks_for_tests() {
    ALLOW_LOOPBACK.store(true, Ordering::Relaxed);
}

/// No redirects (a webhook URL must not bounce the request elsewhere) and short timeouts.
fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("fanout-hub/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(StdDuration::from_secs(5))
            .timeout(SEND_TIMEOUT)
            .build()
            .expect("http client")
    })
}

/// Checks a webhook URL for its service and returns the hint shown instead of the URL.
pub fn validate_url(kind: &str, raw: &str) -> AppResult<String> {
    let invalid = |m: &str| AppError::Validation(m.to_owned());
    let url = url::Url::parse(raw.trim()).map_err(|_| invalid("Die Adresse ist keine gültige URL"))?;
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    if ALLOW_LOOPBACK.load(Ordering::Relaxed) && url.scheme() == "http" && host == "127.0.0.1" {
        return Ok(format!("{host}/…"));
    }
    if url.scheme() != "https" || url.port().is_some() || !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("Die Adresse muss mit https:// beginnen"));
    }
    let ok = match kind {
        "discord" => {
            ["discord.com", "discordapp.com", "ptb.discord.com", "canary.discord.com"].contains(&host.as_str())
                && url.path().starts_with("/api/webhooks/")
        }
        "slack" => host == "hooks.slack.com" && ["/services/", "/workflows/", "/triggers/"].iter().any(|p| url.path().starts_with(p)),
        _ => return Err(invalid("Art muss discord oder slack sein")),
    };
    if !ok {
        return Err(invalid(if kind == "discord" {
            "Das ist keine Discord-Webhook-Adresse (https://discord.com/api/webhooks/…)"
        } else {
            "Das ist keine Slack-Webhook-Adresse (https://hooks.slack.com/…)"
        }));
    }
    Ok(format!("{host}/…"))
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_owned() } else { format!("{}…", s.chars().take(max - 1).collect::<String>()) }
}

fn slack_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The request body for the service.
pub fn render(kind: &str, msg: &Message) -> Value {
    match kind {
        "slack" => {
            let mut text = format!("*{}*", slack_escape(&msg.title));
            if !msg.text.is_empty() {
                text.push('\n');
                text.push_str(&slack_escape(&msg.text));
            }
            for (k, v) in &msg.fields {
                text.push_str(&format!("\n*{}:* {}", slack_escape(k), slack_escape(v)));
            }
            if let Some(url) = &msg.url {
                text.push_str(&format!("\n<{}|Öffnen>", slack_escape(url)));
            }
            json!({ "text": truncate(&text, 3000), "unfurl_links": false })
        }
        _ => {
            let fields: Vec<Value> =
                msg.fields.iter().take(25).map(|(k, v)| json!({ "name": truncate(k, 256), "value": truncate(v, 1024), "inline": true })).collect();
            let mut embed = json!({
                "title": truncate(&msg.title, 256),
                "description": truncate(&msg.text, 4000),
                "color": msg.color,
                "fields": fields,
            });
            if let Some(url) = &msg.url {
                embed["url"] = json!(url);
            }
            json!({ "username": "Fanout", "embeds": [embed], "allowed_mentions": { "parse": [] } })
        }
    }
}

/// A failed delivery. `message` is German and never contains the URL.
#[derive(Debug)]
pub struct DeliveryError {
    pub message: String,
    pub retryable: bool,
}

/// Sends one notification right away.
pub async fn send(kind: &str, url: &str, msg: &Message) -> Result<(), DeliveryError> {
    let response = client().post(url).json(&render(kind, msg)).send().await.map_err(|e| {
        let message = if e.is_timeout() {
            "Zeitüberschreitung – der Dienst hat nicht rechtzeitig geantwortet"
        } else if e.is_connect() {
            "Keine Verbindung zum Dienst möglich"
        } else {
            "Senden fehlgeschlagen"
        };
        DeliveryError { message: message.into(), retryable: true }
    })?;
    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    let code = status.as_u16();
    let message = match code {
        401 | 403 | 404 => format!("Der Webhook wurde abgelehnt oder gelöscht (Code {code}) – Adresse prüfen"),
        429 => "Zu viele Nachrichten – der Dienst bremst, neuer Versuch folgt".into(),
        _ => format!("Der Dienst hat die Nachricht nicht angenommen (Code {code})"),
    };
    Err(DeliveryError { message, retryable: code == 429 || status.is_server_error() })
}

/// Queues `msg` for every active webhook subscribed to `event`. Never fails: notifications must not break the
/// action that caused them, problems are logged.
pub async fn emit(state: &AppState, event: Event, mut msg: Message) {
    msg.color = event.color();
    if let Err(e) = enqueue(state, event, &msg).await {
        tracing::error!(error = %e, event = event.as_str(), "could not queue notification");
    }
}

async fn enqueue(state: &AppState, event: Event, msg: &Message) -> AppResult<()> {
    let payload = serde_json::to_value(msg).map_err(AppError::internal)?;
    let queued = sqlx::query(
        "insert into notification_log (webhook_id, event, payload)
         select id, $1, $2 from webhooks where active and $1 = any(events)",
    )
    .bind(event.as_str())
    .bind(&payload)
    .execute(&state.db)
    .await?;
    if queued.rows_affected() > 0 {
        ensure_job(state, Utc::now()).await?;
    }
    Ok(())
}

/// Makes sure a `notify` job is queued no later than `at`.
async fn ensure_job(state: &AppState, at: DateTime<Utc>) -> AppResult<()> {
    sqlx::query(
        "insert into jobs (kind, run_at) select 'notify', $1
         where not exists (select 1 from jobs where kind = 'notify' and status = 'queued' and run_at <= $1)",
    )
    .bind(at)
    .execute(&state.db)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Due {
    id: Uuid,
    attempts: i32,
    payload: Value,
    kind: String,
    url_enc: Vec<u8>,
}

/// The `notify` job: sends due notifications, plans retries and the next run.
pub async fn deliver_due(state: &AppState) -> AppResult<()> {
    loop {
        // Claim a batch; the lease (next_attempt_at in 2 minutes) keeps another Hub instance from sending twice.
        let due: Vec<Due> = sqlx::query_as(
            "with c as (
                 select id from notification_log where status = 'queued' and next_attempt_at <= now()
                 order by next_attempt_at for update skip locked limit $1
             )
             update notification_log n set attempts = n.attempts + 1, next_attempt_at = now() + interval '2 minutes'
             from c, webhooks w
             where n.id = c.id and w.id = n.webhook_id
             returning n.id, n.attempts, n.payload, w.kind, w.url_enc",
        )
        .bind(BATCH)
        .fetch_all(&state.db)
        .await?;
        if due.is_empty() {
            break;
        }
        for d in due {
            let msg: Message = serde_json::from_value(d.payload).unwrap_or_default();
            let result = match state.crypto.decrypt(&d.url_enc) {
                Ok(url) => send(&d.kind, &url, &msg).await,
                Err(_) => Err(DeliveryError { message: "Webhook-Adresse kann nicht entschlüsselt werden".into(), retryable: false }),
            };
            match result {
                Ok(()) => {
                    sqlx::query("update notification_log set status = 'sent', sent_at = now(), last_error = null where id = $1")
                        .bind(d.id)
                        .execute(&state.db)
                        .await?;
                }
                Err(e) if e.retryable && d.attempts < MAX_ATTEMPTS => {
                    let backoff = Duration::minutes(2_i64.pow((d.attempts - 1).clamp(0, 6) as u32));
                    tracing::warn!(notification = %d.id, attempt = d.attempts, error = %e.message, "notification failed, retrying");
                    sqlx::query("update notification_log set next_attempt_at = now() + $2, last_error = $3 where id = $1")
                        .bind(d.id)
                        .bind(backoff)
                        .bind(&e.message)
                        .execute(&state.db)
                        .await?;
                }
                Err(e) => {
                    tracing::warn!(notification = %d.id, error = %e.message, "notification failed");
                    sqlx::query("update notification_log set status = 'failed', last_error = $2 where id = $1")
                        .bind(d.id)
                        .bind(&e.message)
                        .execute(&state.db)
                        .await?;
                }
            }
        }
    }
    let next: Option<(DateTime<Utc>,)> =
        sqlx::query_as("select min(next_attempt_at) from notification_log where status = 'queued' having count(*) > 0")
            .fetch_optional(&state.db)
            .await?;
    if let Some((at,)) = next {
        ensure_job(state, at).await?;
    }
    sqlx::query("delete from notification_log where status <> 'queued' and created_at < now() - interval '30 days'").execute(&state.db).await?;
    Ok(())
}

// ---------- events raised by the Hub ----------

#[derive(sqlx::FromRow)]
struct TargetInfo {
    post_id: Uuid,
    title: String,
    display_name: String,
    platform: String,
    remote_url: Option<String>,
    error: Option<String>,
}

fn platform_label(p: &str) -> &str {
    match p {
        "youtube" => "YouTube",
        "tiktok" => "TikTok",
        "instagram" => "Instagram",
        other => other,
    }
}

/// `post_published` / `post_failed` for one target (called by the scheduler).
pub async fn target_event(state: &AppState, event: Event, target_id: Uuid) {
    let info: Result<Option<TargetInfo>, sqlx::Error> = sqlx::query_as(
        "select t.post_id, p.title, c.display_name, c.platform, t.remote_url, t.error
         from post_targets t join posts p on p.id = t.post_id join channels c on c.id = t.channel_id where t.id = $1",
    )
    .bind(target_id)
    .fetch_optional(&state.db)
    .await;
    let Ok(Some(t)) = info else { return };
    let channel = format!("{} ({})", t.display_name, platform_label(&t.platform));
    let msg = match event {
        Event::PostPublished => Message {
            title: format!("Veröffentlicht: {}", t.title),
            text: format!("Der Post ist jetzt auf {channel} online."),
            url: t.remote_url,
            fields: vec![("Kanal".into(), channel)],
            ..Message::default()
        },
        _ => Message {
            title: format!("Fehlgeschlagen: {}", t.title),
            text: t.error.unwrap_or_else(|| "Die Veröffentlichung ist fehlgeschlagen.".into()),
            url: None,
            fields: vec![("Kanal".into(), channel), ("Post".into(), t.post_id.to_string())],
            ..Message::default()
        },
    };
    emit(state, event, msg).await;
}

/// `review_requested` (called when a post is submitted).
pub async fn review_requested(state: &AppState, post_id: Uuid, title: &str, by: &str) {
    let msg = Message {
        title: format!("Zur Freigabe: {title}"),
        text: format!("{by} hat den Post zur Freigabe eingereicht."),
        fields: vec![("Post".into(), post_id.to_string())],
        ..Message::default()
    };
    emit(state, Event::ReviewRequested, msg).await;
}

/// `proposal_created`: an agent wants to run a command that needs a human's approval. Meant to be called by the
/// approval gate (work package H1) right after it stored the proposal. `summary` is a short German description
/// of what the agent wants to do, `requested_by` the name of the user the agent acts for.
pub async fn proposal_created(state: &AppState, proposal_id: Uuid, command: &str, summary: &str, requested_by: &str) {
    let msg = Message {
        title: "Ein Agent wartet auf Freigabe".into(),
        text: summary.to_owned(),
        fields: vec![
            ("Im Auftrag von".into(), requested_by.to_owned()),
            ("Aktion".into(), command.to_owned()),
            ("Vorschlag".into(), proposal_id.to_string()),
        ],
        ..Message::default()
    };
    emit(state, Event::ProposalCreated, msg).await;
}

/// `manual_task`: a YouTube community post is due and has to be posted by hand (no public API).
pub async fn manual_task(state: &AppState, task_id: Uuid, post_title: &str, channel: &str, deep_link: &str) {
    let msg = Message {
        title: format!("Jetzt in YouTube Studio posten: {post_title}"),
        text: "Der Community-Post ist fällig. Inhalt in Fanout kopieren, auf YouTube posten und danach als erledigt markieren.".into(),
        url: Some(deep_link.to_owned()),
        fields: vec![("Kanal".into(), channel.to_owned()), ("Aufgabe".into(), task_id.to_string())],
        ..Message::default()
    };
    emit(state, Event::ManualTask, msg).await;
}

/// `abtest_finished`: a title/thumbnail test ended; `winner` is the 1-based variant now live.
pub async fn abtest_finished(state: &AppState, test_id: Uuid, post_title: &str, winner: i32, clear: bool, video_url: &str) {
    let text = if clear {
        format!("Variante {winner} hat klar gewonnen und bleibt online.")
    } else {
        "Kein klarer Sieger – Variante 1 bleibt online.".to_owned()
    };
    let msg = Message {
        title: format!("Test beendet: {post_title}"),
        text,
        url: Some(video_url.to_owned()),
        fields: vec![("Test".into(), test_id.to_string())],
        ..Message::default()
    };
    emit(state, Event::AbTestFinished, msg).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_checked_per_service() {
        assert!(validate_url("discord", "https://discord.com/api/webhooks/1/abc").is_ok());
        assert!(validate_url("discord", "https://evil.example/api/webhooks/1/abc").is_err());
        assert!(validate_url("discord", "http://discord.com/api/webhooks/1/abc").is_err());
        assert!(validate_url("slack", "https://hooks.slack.com/services/T/B/x").is_ok());
        assert!(validate_url("slack", "https://discord.com/api/webhooks/1/abc").is_err());
        assert_eq!(validate_url("slack", "https://hooks.slack.com/services/T/B/x").unwrap(), "hooks.slack.com/…");
    }

    #[test]
    fn renders_without_mentions() {
        let msg = Message { title: "A <b>".into(), text: "@everyone".into(), ..Message::default() };
        assert_eq!(render("discord", &msg)["allowed_mentions"]["parse"], json!([]));
        assert!(render("slack", &msg)["text"].as_str().unwrap().contains("A &lt;b&gt;"));
    }
}
