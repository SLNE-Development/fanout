//! Instagram API with Facebook Login for Business ("API setup with Unified login", graph.facebook.com):
//! Reels/Stories publishing and insights.
//!
//! The login configuration (`config_id`) issues a business integration system user access token (SUAT).
//! It belongs to the client's business portfolio, covers every Instagram account shared with the app, does not
//! expire with the expiry "never" chosen in the configuration, and has no refresh flow.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::{Account, ChannelAuth, Metrics, Outcome, PResult, Platform, PlatformError, PublishInput, TokenSet, caption};
use super::{opt_bool, opt_str, opt_strings};
use super::OAuthApp;
use crate::state::AppState;

const P: Platform = Platform::Instagram;
const AUTH_URL: &str = "https://www.facebook.com/dialog/oauth";
pub const GRAPH: &str = "https://graph.facebook.com";
const VERSION: &str = "v27.0";
/// How long we wait for Instagram to process a container before giving up (containers expire after 24 h).
const MAX_PROCESSING: i64 = 2;
/// Meta asks to poll a container's status about once per minute.
const POLL_SECONDS: i64 = 60;
/// Insights valid for reels today (`plays`, `impressions`, `video_views` … are deprecated/removed).
const REEL_METRICS: &str = "views,reach,likes,comments,shares,saved,ig_reels_avg_watch_time,ig_reels_video_view_total_time";
const STORY_METRICS: &str = "views,reach,shares";

/// Default Graph API host, used by the OAuth exchange (which runs before a channel exists).
fn default_api(path: &str) -> String {
    format!("{GRAPH}/{VERSION}/{path}")
}

/// Graph API URL for calls on behalf of a channel; the host can be overridden (tests).
fn api(state: &AppState, path: &str) -> String {
    format!("{}/{VERSION}/{path}", state.cfg.endpoints.graph)
}

/// GET on the Graph API; the token goes into the `Authorization` header, never into the URL.
fn get(state: &AppState, auth: &ChannelAuth, path: &str) -> reqwest::RequestBuilder {
    state.http.get(api(state, path)).bearer_auth(&auth.access_token)
}

/// Facebook Login for Business dialog. `config_id` replaces `scope`; configurations issuing system user
/// tokens need `response_type=code` together with `override_default_response_type=true`.
pub fn authorize_url(app: &OAuthApp, redirect_uri: &str, state: &str) -> String {
    let mut url = url::Url::parse(AUTH_URL).expect("static url");
    url.query_pairs_mut()
        .append_pair("client_id", &app.client_id)
        .append_pair("config_id", app.config_id.as_deref().unwrap_or_default())
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("override_default_response_type", "true")
        .append_pair("state", state);
    url.to_string()
}

/// The token from the code exchange. A SUAT from a "never" configuration carries no (or a zero) `expires_in`;
/// should a configuration set an expiry, it is stored so the channel shows up as expired – there is no refresh.
fn token_set(v: &Value, scopes: Vec<String>) -> PResult<TokenSet> {
    let access_token = v["access_token"].as_str().ok_or_else(|| PlatformError::fatal("Instagram: kein access_token"))?.to_owned();
    let expires_at = v["expires_in"].as_i64().filter(|s| *s > 0).map(|s| Utc::now() + Duration::seconds(s));
    Ok(TokenSet { access_token, refresh_token: None, expires_at, refresh_expires_at: None, scopes })
}

/// Instagram accounts the token may act for: `data[].id` is the Instagram professional account id
/// used by the publishing endpoints. `/me` itself is the business integration system user.
fn accounts(v: &Value) -> Vec<Account> {
    v["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|acc| {
                    let id = acc["id"].as_str().map(str::to_owned).or_else(|| acc["id"].as_i64().map(|i| i.to_string()))?;
                    let display_name = acc["username"].as_str().map(|u| format!("@{u}")).unwrap_or_else(|| format!("Instagram {id}"));
                    Some(Account { external_id: id, display_name })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Granted permissions from `/me/permissions` (best effort – an empty list if the call is not allowed).
fn granted(v: &Value) -> Vec<String> {
    v["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|p| p["status"].as_str().is_none_or(|s| s == "granted"))
                .filter_map(|p| p["permission"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

pub async fn exchange(http: &reqwest::Client, app: &OAuthApp, redirect: &str, code: &str) -> PResult<(TokenSet, Vec<Account>)> {
    // Documented as a GET with the secret in the query; reqwest errors are reported without the URL.
    let v = super::json(
        P,
        http.get(default_api("oauth/access_token"))
            .query(&[
                ("client_id", app.client_id.as_str()),
                ("client_secret", app.client_secret.as_str()),
                ("redirect_uri", redirect),
                ("code", code),
            ])
            .send()
            .await?,
    )
    .await?;
    let token = v["access_token"].as_str().ok_or_else(|| PlatformError::fatal("Instagram: kein access_token"))?;
    let scopes = match http.get(default_api("me/permissions")).bearer_auth(token).send().await {
        Ok(r) => super::json(P, r).await.map(|v| granted(&v)).unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let set = token_set(&v, scopes)?;
    let mut list = Vec::new();
    let mut after: Option<String> = None;
    // Paged like every Graph API edge; a business rarely shares more than a handful of accounts.
    for _ in 0..20 {
        let mut query = vec![("fields", "id,username".to_owned()), ("limit", "100".to_owned())];
        if let Some(cursor) = &after {
            query.push(("after", cursor.clone()));
        }
        let page =
            super::json(P, http.get(default_api("me/assigned_instagram_accounts")).query(&query).bearer_auth(&set.access_token).send().await?)
                .await?;
        list.extend(accounts(&page));
        after = page
            .pointer("/paging/cursors/after")
            .and_then(Value::as_str)
            .filter(|_| page.pointer("/paging/next").is_some())
            .map(str::to_owned);
        if after.is_none() {
            break;
        }
    }
    if list.is_empty() {
        return Err(PlatformError::fatal(
            "Instagram: Es wurde kein Instagram-Konto freigegeben – bitte beim Verbinden mindestens ein Konto auswählen",
        ));
    }
    Ok((set, list))
}

/// A signed URL from which Instagram downloads the file (valid for a day).
fn public_url(state: &AppState, media_id: &str) -> String {
    super::public_media_url(state, media_id)
}

/// Tagged users; on images Instagram requires a position, so tags sit in the middle of the image.
fn user_tags(o: &Value, image: bool) -> Option<String> {
    let tags = opt_strings(o, "user_tags");
    (!tags.is_empty()).then(|| {
        json!(tags
            .iter()
            .map(|u| {
                let name = u.trim_start_matches('@');
                if image { json!({ "username": name, "x": 0.5, "y": 0.5 }) } else { json!({ "username": name }) }
            })
            .collect::<Vec<_>>())
        .to_string()
    })
}

/// Caption, collaborators and location: shared by reels, image posts and the carousel container.
fn feed_params(input: &PublishInput, params: &mut Vec<(&'static str, String)>) {
    let o = &input.options;
    params.push(("caption", caption(input).chars().take(2200).collect()));
    let collaborators = opt_strings(o, "collaborators");
    if !collaborators.is_empty() {
        let names: Vec<_> = collaborators.iter().map(|c| c.trim_start_matches('@').to_owned()).take(3).collect();
        params.push(("collaborators", json!(names).to_string()));
    }
    if let Some(location) = opt_str(o, "location_id") {
        params.push(("location_id", location.to_owned()));
    }
}

async fn post_container(state: &AppState, auth: &ChannelAuth, params: &[(&str, String)]) -> PResult<String> {
    let v = super::json(
        P,
        state.http.post(api(state, &format!("{}/media", auth.external_id))).bearer_auth(&auth.access_token).form(params).send().await?,
    )
    .await?;
    v["id"].as_str().map(str::to_owned).ok_or_else(|| PlatformError::retry("Instagram: keine Container-ID"))
}

/// Container of a gallery post. One image: an image post (or image story). Several entries: a carousel –
/// one item container per entry (`is_carousel_item`), all of them finished processing, then the carousel
/// container with `children`. Returns `None` while item containers are still processing.
async fn gallery_container(state: &AppState, auth: &ChannelAuth, input: &PublishInput, progress: &mut Value) -> PResult<Option<String>> {
    let o = &input.options;
    let story = opt_str(o, "media_type") == Some("STORIES");
    if input.items.len() == 1 {
        let item = &input.items[0];
        let mut params: Vec<(&str, String)> = vec![("image_url", public_url(state, &item.media_id.to_string()))];
        if let Some(tags) = user_tags(o, true) {
            params.push(("user_tags", tags));
        }
        if story {
            params.push(("media_type", "STORIES".into()));
        } else {
            feed_params(input, &mut params);
            if !item.alt_text.is_empty() {
                params.push(("alt_text", item.alt_text.chars().take(1000).collect()));
            }
        }
        return post_container(state, auth, &params).await.map(Some);
    }

    if !progress["children"].is_array() {
        progress["children"] = json!([]);
        progress["started_at"] = json!(Utc::now());
    }
    // Item containers are created one by one and remembered, so a retry does not create them twice.
    for (n, item) in input.items.iter().enumerate().skip(progress["children"].as_array().map_or(0, Vec::len)) {
        let url = public_url(state, &item.media_id.to_string());
        let mut params: Vec<(&str, String)> = vec![("is_carousel_item", "true".into())];
        if item.is_video() {
            params.push(("media_type", "VIDEO".into()));
            params.push(("video_url", url));
        } else {
            params.push(("image_url", url));
            if !item.alt_text.is_empty() {
                params.push(("alt_text", item.alt_text.chars().take(1000).collect()));
            }
            if n == 0
                && let Some(tags) = user_tags(o, true)
            {
                params.push(("user_tags", tags));
            }
        }
        let id = post_container(state, auth, &params).await?;
        progress["children"].as_array_mut().expect("array").push(json!(id));
        crate::scheduler::save_progress(state, input, progress).await?;
    }
    let children: Vec<String> = progress["children"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    for child in &children {
        let status = super::json(P, get(state, auth, child).query(&[("fields", "status_code,status")]).send().await?).await?;
        match status["status_code"].as_str().unwrap_or("") {
            "FINISHED" => {}
            "ERROR" | "EXPIRED" => {
                // A broken item cannot be repaired: start the carousel over on the next attempt.
                progress.as_object_mut().map(|p| p.remove("children"));
                crate::scheduler::save_progress(state, input, progress).await?;
                return Err(PlatformError::fatal(format!(
                    "Instagram konnte einen Karussell-Eintrag nicht verarbeiten: {}",
                    status["status"].as_str().unwrap_or("unbekannter Fehler")
                )));
            }
            _ => {
                let started: Option<DateTime<Utc>> = serde_json::from_value(progress["started_at"].clone()).ok();
                if started.is_some_and(|s| Utc::now() - s > Duration::hours(MAX_PROCESSING)) {
                    return Err(PlatformError::fatal("Instagram hat das Karussell nach 2 Stunden noch nicht verarbeitet"));
                }
                return Ok(None);
            }
        }
    }
    let mut params: Vec<(&str, String)> = vec![("media_type", "CAROUSEL".into()), ("children", children.join(","))];
    feed_params(input, &mut params);
    post_container(state, auth, &params).await.map(Some)
}

async fn create_container(state: &AppState, auth: &ChannelAuth, input: &PublishInput) -> PResult<String> {
    let o = &input.options;
    let story = opt_str(o, "media_type") == Some("STORIES");
    let mut params: Vec<(&str, String)> = vec![
        ("media_type", if story { "STORIES" } else { "REELS" }.into()),
        ("video_url", public_url(state, &input.media_id.to_string())),
    ];
    // user_tags work for reels and stories; everything else below is reels-only.
    if let Some(tags) = user_tags(o, false) {
        params.push(("user_tags", tags));
    }
    if !story {
        feed_params(input, &mut params);
        params.push(("share_to_feed", opt_bool(o, "share_to_feed", true).to_string()));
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
    post_container(state, auth, &params).await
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
        let id = if input.kind == "gallery" {
            match gallery_container(state, auth, input, &mut progress).await? {
                Some(id) => id,
                None => {
                    crate::scheduler::save_progress(state, input, &progress).await?;
                    return Ok(pending(progress, POLL_SECONDS));
                }
            }
        } else {
            create_container(state, auth, input).await?
        };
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
                        "Instagram konnte den Beitrag nicht verarbeiten: {}",
                        status["status"].as_str().unwrap_or("unbekannter Fehler")
                    )));
                }
                // IN_PROGRESS
                _ => {
                    let started: Option<DateTime<Utc>> = serde_json::from_value(progress["started_at"].clone()).ok();
                    if started.is_some_and(|s| Utc::now() - s > Duration::hours(MAX_PROCESSING)) {
                        return Err(PlatformError::fatal("Instagram hat den Beitrag nach 2 Stunden noch nicht verarbeitet"));
                    }
                    return Ok(pending(progress, POLL_SECONDS));
                }
            }
            let published = super::json(
                P,
                state
                    .http
                    .post(api(state, &format!("{}/media_publish", auth.external_id)))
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
    // `/me` is the system user behind the token; ask the Instagram account itself.
    let v = super::json(P, get(state, auth, &auth.external_id).query(&[("fields", "followers_count")]).send().await?).await?;
    Ok(v["followers_count"].as_i64())
}

// ---------- comments (first comment, inbox) ----------

/// Facebook Login for Business / Unified Login permission for reading, writing and moderating comments.
pub const COMMENTS_PERMISSION: &str = "instagram_manage_comments";
pub const MISSING_COMMENTS_PERMISSION: &str = "Instagram: Dem Kanal fehlt die Berechtigung „instagram_manage_comments“ – in der Meta-App freischalten, \
     zur Login-Konfiguration hinzufügen und den Kanal neu verbinden (siehe Plattform-Setup)";

/// Fails early when the stored permissions of the channel are known and do not include comments.
/// (An empty list means the permissions could not be read when connecting – then the call itself decides.)
pub fn require_comments_permission(scopes: &[String]) -> PResult<()> {
    if scopes.is_empty() || scopes.iter().any(|s| s == COMMENTS_PERMISSION) {
        Ok(())
    } else {
        Err(PlatformError::fatal(MISSING_COMMENTS_PERMISSION))
    }
}

/// Graph errors #10 / #200 (and their "permission" texts) mean the token lacks the comments permission.
fn comment_error(e: PlatformError) -> PlatformError {
    let m = e.message.to_lowercase();
    if m.contains("(#10)") || m.contains("(#200)") || m.contains("permission") {
        PlatformError::fatal(MISSING_COMMENTS_PERMISSION)
    } else {
        e
    }
}

async fn send_comment(state: &AppState, auth: &ChannelAuth, path: &str, text: &str) -> PResult<String> {
    let text: String = text.chars().take(2200).collect();
    let v = super::json(P, state.http.post(api(state, path)).bearer_auth(&auth.access_token).form(&[("message", text)]).send().await?)
        .await
        .map_err(comment_error)?;
    v["id"].as_str().map(str::to_owned).ok_or_else(|| PlatformError::retry("Instagram: keine Kommentar-ID"))
}

/// Comments on a published media object (`POST /{media-id}/comments`).
pub async fn post_comment(state: &AppState, auth: &ChannelAuth, media_id: &str, text: &str) -> PResult<String> {
    send_comment(state, auth, &format!("{media_id}/comments"), text).await
}

/// Replies to a comment (`POST /{comment-id}/replies`).
pub async fn reply(state: &AppState, auth: &ChannelAuth, comment_id: &str, text: &str) -> PResult<String> {
    send_comment(state, auth, &format!("{comment_id}/replies"), text).await
}

/// Hides or shows a comment (`POST /{comment-id}?hide=…`).
pub async fn hide(state: &AppState, auth: &ChannelAuth, comment_id: &str, hidden: bool) -> PResult<()> {
    super::json(
        P,
        state.http.post(api(state, comment_id)).bearer_auth(&auth.access_token).form(&[("hide", hidden.to_string())]).send().await?,
    )
    .await
    .map_err(comment_error)?;
    Ok(())
}

pub async fn delete_comment(state: &AppState, auth: &ChannelAuth, comment_id: &str) -> PResult<()> {
    let resp = state.http.delete(api(state, comment_id)).bearer_auth(&auth.access_token).send().await?;
    super::json(P, resp).await.map_err(comment_error)?;
    Ok(())
}

/// Top-level comments of one media object, newest first (one page of up to 50 – enough per sync run).
pub async fn comments(state: &AppState, auth: &ChannelAuth, media_id: &str) -> PResult<Vec<super::RemoteComment>> {
    let v = super::json(
        P,
        get(state, auth, &format!("{media_id}/comments"))
            .query(&[("fields", "id,text,timestamp,username,like_count,hidden,replies{username}"), ("limit", "50")])
            .send()
            .await?,
    )
    .await
    .map_err(comment_error)?;
    let own = auth.display_name.trim_start_matches('@');
    Ok(v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let replies = c["replies"]["data"].as_array();
            Some(super::RemoteComment {
                remote_id: c["id"].as_str()?.to_owned(),
                media_id: media_id.to_owned(),
                author_name: c["username"].as_str().unwrap_or("").to_owned(),
                own: c["username"].as_str() == Some(own),
                text: c["text"].as_str().unwrap_or("").to_owned(),
                like_count: c["like_count"].as_i64().unwrap_or(0),
                reply_count: replies.map_or(0, |r| r.len() as i64),
                published_at: c["timestamp"].as_str().and_then(super::parse_time).unwrap_or_else(Utc::now),
                answered: replies.is_some_and(|r| r.iter().any(|x| x["username"].as_str() == Some(own))),
                hidden: c["hidden"].as_bool().unwrap_or(false),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> OAuthApp {
        OAuthApp { client_id: "123".into(), client_secret: "s3cret".into(), config_id: Some("cfg-9".into()) }
    }

    #[test]
    fn authorize_url_uses_login_configuration() {
        let url = url::Url::parse(&authorize_url(&app(), "https://hub.test/oauth/instagram/callback", "st")).unwrap();
        assert_eq!(url.host_str(), Some("www.facebook.com"));
        assert_eq!(url.path(), "/dialog/oauth");
        let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(q["client_id"], "123");
        assert_eq!(q["config_id"], "cfg-9");
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["override_default_response_type"], "true");
        assert_eq!(q["state"], "st");
        assert_eq!(q["redirect_uri"], "https://hub.test/oauth/instagram/callback");
        assert!(!q.contains_key("scope"));
        assert!(!q.contains_key("display"));
        assert!(!q.contains_key("client_secret"));
    }

    #[test]
    fn suat_without_expiry_is_stored_without_expiry() {
        let set = token_set(&json!({ "access_token": "t", "token_type": "bearer" }), vec![]).unwrap();
        assert!(set.expires_at.is_none() && set.refresh_token.is_none());
        let set = token_set(&json!({ "access_token": "t", "expires_in": 0 }), vec![]).unwrap();
        assert!(set.expires_at.is_none());
        let set = token_set(&json!({ "access_token": "t", "expires_in": 3600 }), vec![]).unwrap();
        assert!(set.expires_at.is_some());
        assert!(token_set(&json!({}), vec![]).is_err());
    }

    #[test]
    fn parses_assigned_instagram_accounts() {
        let list = accounts(&json!({ "data": [
            { "id": "1784", "username": "brand" },
            { "id": 1785 },
            { "username": "no-id" }
        ] }));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].external_id, "1784");
        assert_eq!(list[0].display_name, "@brand");
        assert_eq!(list[1].external_id, "1785");
        assert_eq!(list[1].display_name, "Instagram 1785");
        assert!(accounts(&json!({})).is_empty());
    }

    #[test]
    fn keeps_only_granted_permissions() {
        let v = json!({ "data": [
            { "permission": "instagram_basic", "status": "granted" },
            { "permission": "instagram_manage_insights", "status": "declined" },
            { "permission": "instagram_content_publish" }
        ] });
        assert_eq!(granted(&v), vec!["instagram_basic", "instagram_content_publish"]);
    }
}
