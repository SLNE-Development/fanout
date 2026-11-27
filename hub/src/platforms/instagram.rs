//! Instagram API with Instagram Login (graph.instagram.com): Reels/Stories publishing and insights.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::{Account, ChannelAuth, Metrics, Outcome, PResult, Platform, PlatformError, PublishInput, TokenSet, caption};
use super::{expires_in, opt_bool, opt_str, opt_strings};
use crate::config::OAuthApp;
use crate::state::AppState;

const P: Platform = Platform::Instagram;
const AUTH_URL: &str = "https://www.instagram.com/oauth/authorize";
const SHORT_TOKEN_URL: &str = "https://api.instagram.com/oauth/access_token";
const GRAPH: &str = "https://graph.instagram.com";
const VERSION: &str = "v27.0";
pub const SCOPES: &str = "instagram_business_basic,instagram_business_content_publish,instagram_business_manage_insights";
/// How long we wait for Instagram to process a container before giving up (containers expire after 24 h).
const MAX_PROCESSING: i64 = 2;
/// Meta asks to poll a container's status about once per minute.
const POLL_SECONDS: i64 = 60;
/// Insights valid for reels today (`plays`, `impressions`, `video_views` … are deprecated/removed).
const REEL_METRICS: &str = "views,reach,likes,comments,shares,saved,ig_reels_avg_watch_time,ig_reels_video_view_total_time";
const STORY_METRICS: &str = "views,reach,shares";

fn api(path: &str) -> String {
    format!("{GRAPH}/{VERSION}/{path}")
}

/// GET on the Graph API; the token goes into the `Authorization` header, never into the URL.
fn get(state: &AppState, auth: &ChannelAuth, path: &str) -> reqwest::RequestBuilder {
    state.http.get(api(path)).bearer_auth(&auth.access_token)
}

pub fn authorize_url(app: &OAuthApp, redirect_uri: &str, state: &str) -> String {
    let mut url = url::Url::parse(AUTH_URL).expect("static url");
    url.query_pairs_mut()
        .append_pair("client_id", &app.client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPES)
        .append_pair("state", state);
    url.to_string()
}

fn long_lived(v: &Value, scopes: Vec<String>) -> PResult<TokenSet> {
    let access_token = v["access_token"].as_str().ok_or_else(|| PlatformError::fatal("Instagram: kein access_token"))?.to_owned();
    Ok(TokenSet {
        access_token,
        refresh_token: None,
        expires_at: expires_in(v, "expires_in").or_else(|| Some(Utc::now() + Duration::days(60))),
        refresh_expires_at: None,
        scopes,
    })
}

fn default_scopes() -> Vec<String> {
    SCOPES.split(',').map(str::to_owned).collect()
}

pub async fn exchange(http: &reqwest::Client, app: &OAuthApp, redirect: &str, code: &str) -> PResult<(TokenSet, Account)> {
    // Instagram appends `#_` to the redirect; it is not part of the code.
    let code = code.trim_end_matches("#_");
    let short = super::json(
        P,
        http.post(SHORT_TOKEN_URL)
            .form(&[
                ("client_id", app.client_id.as_str()),
                ("client_secret", app.client_secret.as_str()),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect),
                ("code", code),
            ])
            .send()
            .await?,
    )
    .await?;
    // The documented response wraps the token in `data: [ … ]`; accept a flat object as well.
    let short = short.get("data").and_then(|d| d.get(0)).cloned().unwrap_or(short);
    let short_token = short["access_token"].as_str().ok_or_else(|| PlatformError::fatal("Instagram: kein access_token"))?;
    let scopes = match &short["permissions"] {
        Value::String(s) => s.split(',').map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect(),
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        _ => default_scopes(),
    };
    // Documented as a GET with the secret in the query; reqwest errors are reported without the URL.
    let long = super::json(
        P,
        http.get(format!("{GRAPH}/access_token"))
            .query(&[("grant_type", "ig_exchange_token"), ("client_secret", app.client_secret.as_str()), ("access_token", short_token)])
            .send()
            .await?,
    )
    .await?;
    let set = long_lived(&long, scopes)?;
    let me = super::json(P, http.get(api("me")).query(&[("fields", "user_id,username")]).bearer_auth(&set.access_token).send().await?).await?;
    // `user_id` is the professional account id (<IG_ID>) used by the publishing endpoints; `id` is app-scoped.
    let external_id = me["user_id"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| me["user_id"].as_i64().map(|i| i.to_string()))
        .or_else(|| me["id"].as_str().map(str::to_owned))
        .ok_or_else(|| PlatformError::fatal("Instagram: keine Konto-ID"))?;
    let display_name = me["username"].as_str().map(|u| format!("@{u}")).unwrap_or_else(|| "Instagram-Konto".into());
    Ok((set, Account { external_id, display_name }))
}

pub async fn refresh(http: &reqwest::Client, access_token: &str) -> PResult<TokenSet> {
    let v = super::json(
        P,
        http.get(format!("{GRAPH}/refresh_access_token"))
            .query(&[("grant_type", "ig_refresh_token"), ("access_token", access_token)])
            .send()
            .await?,
    )
    .await?;
    long_lived(&v, default_scopes())
}

/// A signed URL from which Instagram downloads the file (valid for a day).
fn public_url(state: &AppState, media_id: &str) -> String {
    let expires = (Utc::now() + Duration::hours(24)).timestamp();
    let sig = state.crypto.sign_media(media_id, expires);
    let mut url = state.cfg.public_base_url.clone();
    url.set_path(&format!("/public/media/{media_id}"));
    url.query_pairs_mut().append_pair("exp", &expires.to_string()).append_pair("sig", &sig);
    url.to_string()
}

fn user_tags(o: &Value) -> Option<String> {
    let tags = opt_strings(o, "user_tags");
    (!tags.is_empty()).then(|| json!(tags.iter().map(|u| json!({ "username": u.trim_start_matches('@') })).collect::<Vec<_>>()).to_string())
}

async fn create_container(state: &AppState, auth: &ChannelAuth, input: &PublishInput) -> PResult<String> {
    let o = &input.options;
    let story = opt_str(o, "media_type") == Some("STORIES");
    let mut params: Vec<(&str, String)> = vec![
        ("media_type", if story { "STORIES" } else { "REELS" }.into()),
        ("video_url", public_url(state, &input.media_id.to_string())),
    ];
    // user_tags work for reels and stories; everything else below is reels-only.
    if let Some(tags) = user_tags(o) {
        params.push(("user_tags", tags));
    }
    if !story {
        params.push(("caption", caption(input).chars().take(2200).collect()));
        params.push(("share_to_feed", opt_bool(o, "share_to_feed", true).to_string()));
        let collaborators = opt_strings(o, "collaborators");
        if !collaborators.is_empty() {
            let names: Vec<_> = collaborators.iter().map(|c| c.trim_start_matches('@').to_owned()).take(3).collect();
            params.push(("collaborators", json!(names).to_string()));
        }
        if let Some(location) = opt_str(o, "location_id") {
            params.push(("location_id", location.to_owned()));
        }
        if let Some(audio) = opt_str(o, "audio_name") {
            params.push(("audio_name", audio.to_owned()));
        }
        if opt_bool(o, "trial_reel", false) {
            let strategy = opt_str(o, "trial_graduation").filter(|s| *s == "SS_PERFORMANCE").unwrap_or("MANUAL");
            params.push(("trial_params", json!({ "graduation_strategy": strategy }).to_string()));
        }
        if opt_bool(o, "is_ai_generated", false) {
            params.push(("is_ai_generated", "true".into()));
        }
        match input.cover.as_ref() {
            Some(c) if c["kind"] == "image" => {
                if let Some(id) = c["media_id"].as_str() {
                    params.push(("cover_url", public_url(state, id)));
                }
            }
            Some(c) if c["kind"] == "frame" => {
                if let Some(ms) = c["time_ms"].as_i64() {
                    params.push(("thumb_offset", ms.to_string()));
                }
            }
            _ => {}
        }
    }
    let v = super::json(
        P,
        state.http.post(api(&format!("{}/media", auth.external_id))).bearer_auth(&auth.access_token).form(&params).send().await?,
    )
    .await?;
    v["id"].as_str().map(str::to_owned).ok_or_else(|| PlatformError::retry("Instagram: keine Container-ID"))
}

/// `(used, total)` of the account's API publishing quota for the last 24 hours.
async fn publishing_limit(state: &AppState, auth: &ChannelAuth) -> PResult<Option<(i64, i64)>> {
    let v = super::json(
        P,
        get(state, auth, &format!("{}/content_publishing_limit", auth.external_id)).query(&[("fields", "quota_usage,config")]).send().await?,
    )
    .await?;
    let entry = &v["data"][0];
    Ok(entry["quota_usage"].as_i64().zip(entry["config"]["quota_total"].as_i64()))
}

fn pending(progress: Value, seconds: i64) -> Outcome {
    Outcome::Pending { progress, status: "processing", at: Utc::now() + Duration::seconds(seconds), remote_id: None, remote_url: None }
}

pub async fn publish(state: &AppState, auth: &ChannelAuth, input: &PublishInput) -> PResult<Outcome> {
    let mut progress = if input.progress.is_object() { input.progress.clone() } else { json!({}) };

    let Some(container) = progress["container_id"].as_str().map(str::to_owned) else {
        // Over the 24 h publishing quota, media_publish would fail: wait instead of creating a container that expires.
        match publishing_limit(state, auth).await {
            Ok(Some((used, total))) if used >= total => return Ok(pending(progress, 30 * 60)),
            Err(e) if e.retryable => return Err(e),
            _ => {}
        }
        let id = create_container(state, auth, input).await?;
        progress["container_id"] = json!(id);
        progress["started_at"] = json!(Utc::now());
        crate::scheduler::save_progress(state, input, &progress).await?;
        return Ok(pending(progress, POLL_SECONDS));
    };

    let media_id = match progress["media_id"].as_str() {
        Some(id) => id.to_owned(),
        None => {
            let status = super::json(P, get(state, auth, &container).query(&[("fields", "status_code,status")]).send().await?).await?;
            match status["status_code"].as_str().unwrap_or("") {
                "FINISHED" => {}
                "PUBLISHED" => {
                    return Err(PlatformError::fatal(
                        "Instagram meldet den Container als bereits veröffentlicht, die Beitrags-ID ist aber unbekannt",
                    ));
                }
                "ERROR" | "EXPIRED" => {
                    return Err(PlatformError::fatal(format!(
                        "Instagram konnte das Video nicht verarbeiten: {}",
                        status["status"].as_str().unwrap_or("unbekannter Fehler")
                    )));
                }
                // IN_PROGRESS
                _ => {
                    let started: Option<DateTime<Utc>> = serde_json::from_value(progress["started_at"].clone()).ok();
                    if started.is_some_and(|s| Utc::now() - s > Duration::hours(MAX_PROCESSING)) {
                        return Err(PlatformError::fatal("Instagram hat das Video nach 2 Stunden noch nicht verarbeitet"));
                    }
                    return Ok(pending(progress, POLL_SECONDS));
                }
            }
            let published = super::json(
                P,
                state
                    .http
                    .post(api(&format!("{}/media_publish", auth.external_id)))
                    .bearer_auth(&auth.access_token)
                    .form(&[("creation_id", container.as_str())])
                    .send()
                    .await?,
            )
            .await?;
            let id = published["id"].as_str().ok_or_else(|| PlatformError::retry("Instagram: keine Media-ID"))?.to_owned();
            progress["media_id"] = json!(id);
            crate::scheduler::save_progress(state, input, &progress).await?;
            id
        }
    };
    let link = super::json(P, get(state, auth, &media_id).query(&[("fields", "permalink")]).send().await?)
        .await
        .ok()
        .and_then(|v| v["permalink"].as_str().map(str::to_owned));
    Ok(Outcome::Done { remote_id: media_id, remote_url: link })
}

fn insight(data: &Value, name: &str) -> Option<i64> {
    data.as_array()?.iter().find(|m| m["name"] == name).and_then(|m| {
        let value = m["values"].get(0).map(|v| &v["value"]).filter(|v| !v.is_null()).unwrap_or(&m["total_value"]["value"]);
        value.as_i64().or_else(|| value.as_f64().map(|f| f.round() as i64))
    })
}

async fn insights(state: &AppState, auth: &ChannelAuth, id: &str, metrics: &str) -> PResult<Value> {
    let v = super::json(P, get(state, auth, &format!("{id}/insights")).query(&[("metric", metrics)]).send().await?).await?;
    Ok(v["data"].clone())
}

pub async fn metrics(state: &AppState, auth: &ChannelAuth, ids: &[String]) -> PResult<HashMap<String, Metrics>> {
    let mut out = HashMap::new();
    for id in ids {
        let metrics = match insights(state, auth, id, REEL_METRICS).await {
            Ok(d) => Metrics {
                views: insight(&d, "views").unwrap_or(0),
                likes: insight(&d, "likes").unwrap_or(0),
                comments: insight(&d, "comments").unwrap_or(0),
                shares: insight(&d, "shares").unwrap_or(0),
                saves: insight(&d, "saved"),
                reach: insight(&d, "reach"),
                // Both reel times are reported in milliseconds.
                watch_time_minutes: insight(&d, "ig_reels_video_view_total_time").map(|ms| ms as f64 / 60_000.0),
                avg_view_duration_s: insight(&d, "ig_reels_avg_watch_time").map(|ms| ms as f64 / 1000.0),
            },
            Err(e) if e.retryable => return Err(e),
            // Stories reject reel metrics: try story metrics, then the basic counters.
            Err(_) => match insights(state, auth, id, STORY_METRICS).await {
                Ok(d) => Metrics {
                    views: insight(&d, "views").unwrap_or(0),
                    shares: insight(&d, "shares").unwrap_or(0),
                    reach: insight(&d, "reach"),
                    ..Default::default()
                },
                Err(e) if e.retryable => return Err(e),
                Err(_) => {
                    let v = super::json(P, get(state, auth, id).query(&[("fields", "like_count,comments_count")]).send().await?).await?;
                    Metrics {
                        likes: v["like_count"].as_i64().unwrap_or(0),
                        comments: v["comments_count"].as_i64().unwrap_or(0),
                        ..Default::default()
                    }
                }
            },
        };
        out.insert(id.clone(), metrics);
    }
    Ok(out)
}

pub async fn followers(state: &AppState, auth: &ChannelAuth) -> PResult<Option<i64>> {
    let v = super::json(P, get(state, auth, "me").query(&[("fields", "followers_count")]).send().await?).await?;
    Ok(v["followers_count"].as_i64())
}
