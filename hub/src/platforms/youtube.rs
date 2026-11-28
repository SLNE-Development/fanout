//! YouTube Data API v3 + YouTube Analytics API.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::{Account, ChannelAuth, Metrics, Outcome, PResult, Platform, PlatformError, PublishInput, TokenSet, caption, check};
use super::{expires_in, opt_bool, opt_str, opt_strings};
use super::OAuthApp;
use crate::state::AppState;

const P: Platform = Platform::YouTube;
const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const API: &str = "https://www.googleapis.com/youtube/v3";
pub const UPLOAD_API: &str = "https://www.googleapis.com/upload/youtube/v3";
pub const ANALYTICS: &str = "https://youtubeanalytics.googleapis.com/v2/reports";
/// `youtube.force-ssl` covers everything `youtube` does and is the scope `captions.insert` requires.
pub const SCOPES: &str = "https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.force-ssl https://www.googleapis.com/auth/yt-analytics.readonly";
/// Documented limits: thumbnails ≤ 50 MB (image/jpeg, image/png); captions are capped lower here to bound memory.
const MAX_THUMBNAIL_BYTES: i64 = 50 * 1024 * 1024;
const MAX_CAPTION_BYTES: i64 = 1024 * 1024;
/// How long a custom thumbnail waits for YouTube's processing (thumbnails.set for Shorts needs it finished).
const MAX_THUMBNAIL_WAIT: i64 = 2;

/// Data API URL (host overridable for tests).
fn api(state: &AppState, path: &str) -> String {
    format!("{}/{path}", state.cfg.endpoints.youtube_api)
}

fn upload_api(state: &AppState, path: &str) -> String {
    format!("{}/{path}", state.cfg.endpoints.youtube_upload)
}

pub fn authorize_url(app: &OAuthApp, redirect_uri: &str, state: &str) -> String {
    let mut url = url::Url::parse(AUTH_URL).expect("static url");
    url.query_pairs_mut()
        .append_pair("client_id", &app.client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPES)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("include_granted_scopes", "true")
        .append_pair("state", state);
    url.to_string()
}

fn tokens(v: &Value) -> PResult<TokenSet> {
    let access_token = v["access_token"].as_str().ok_or_else(|| PlatformError::fatal("YouTube: kein access_token"))?.to_owned();
    Ok(TokenSet {
        access_token,
        refresh_token: v["refresh_token"].as_str().map(str::to_owned),
        expires_at: expires_in(v, "expires_in"),
        refresh_expires_at: None,
        scopes: v["scope"].as_str().unwrap_or(SCOPES).split(' ').map(str::to_owned).collect(),
    })
}

pub async fn exchange(http: &reqwest::Client, app: &OAuthApp, redirect: &str, code: &str) -> PResult<(TokenSet, Account)> {
    let resp = http
        .post(TOKEN_URL)
        .form(&[
            ("code", code),
            ("client_id", &app.client_id),
            ("client_secret", &app.client_secret),
            ("redirect_uri", redirect),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .await?;
    let set = tokens(&super::json(P, resp).await?)?;
    let channels = super::json(P, http.get(format!("{API}/channels")).query(&[("part", "snippet"), ("mine", "true")]).bearer_auth(&set.access_token).send().await?).await?;
    let item = channels["items"].get(0).ok_or_else(|| PlatformError::fatal("Dieses Google-Konto hat keinen YouTube-Kanal"))?;
    let account = Account {
        external_id: item["id"].as_str().unwrap_or_default().to_owned(),
        display_name: item["snippet"]["title"].as_str().unwrap_or("YouTube-Kanal").to_owned(),
    };
    Ok((set, account))
}

pub async fn refresh(http: &reqwest::Client, app: &OAuthApp, refresh_token: &str) -> PResult<TokenSet> {
    let resp = http
        .post(TOKEN_URL)
        .form(&[
            ("client_id", app.client_id.as_str()),
            ("client_secret", app.client_secret.as_str()),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await?;
    let mut set = tokens(&super::json(P, resp).await?)?;
    if set.refresh_token.is_none() {
        set.refresh_token = Some(refresh_token.to_owned());
    }
    Ok(set)
}

fn watch_url(id: &str) -> String {
    format!("https://www.youtube.com/watch?v={id}")
}

/// Whether the release time is (practically) now – then the video goes live directly instead of via publishAt.
fn releases_now(publish_at: DateTime<Utc>) -> bool {
    publish_at <= Utc::now() + Duration::minutes(2)
}

/// YouTube rejects `<` and `>` in titles, descriptions and tags.
fn clean(text: &str) -> String {
    text.chars().filter(|c| *c != '<' && *c != '>').collect()
}

/// Cuts `text` to at most `max` UTF-8 bytes without splitting a character.
fn truncate_bytes(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Keeps tags while their combined length stays within 500 characters (commas count, and tags with
/// spaces count as if quoted).
fn limit_tags(tags: Vec<String>) -> Vec<String> {
    let mut used = 0;
    let mut out = Vec::new();
    for tag in tags {
        let tag = clean(&tag).trim().to_owned();
        if tag.is_empty() {
            continue;
        }
        let len = tag.chars().count() + if tag.contains(' ') { 2 } else { 0 } + usize::from(!out.is_empty());
        if used + len > 500 {
            break;
        }
        used += len;
        out.push(tag);
    }
    out
}

fn video_resource(input: &PublishInput) -> Value {
    let o = &input.options;
    let privacy = opt_str(o, "privacy").unwrap_or("public");
    let mut status = json!({
        "selfDeclaredMadeForKids": opt_bool(o, "made_for_kids", false),
        "embeddable": opt_bool(o, "embeddable", true),
        "publicStatsViewable": opt_bool(o, "public_stats_viewable", true),
        "license": opt_str(o, "license").unwrap_or("youtube"),
        "containsSyntheticMedia": opt_bool(o, "contains_synthetic_media", false),
    });
    if releases_now(input.publish_at) {
        status["privacyStatus"] = json!(privacy);
    } else {
        status["privacyStatus"] = json!("private");
        if privacy == "public" {
            status["publishAt"] = json!(input.publish_at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        }
    }
    let title: String = clean(opt_str(o, "title").unwrap_or(&input.title)).chars().take(100).collect();
    let mut snippet = json!({
        "title": title,
        "description": truncate_bytes(&clean(&caption(input)), 5000),
        "tags": limit_tags(opt_strings(o, "tags")),
        "categoryId": opt_str(o, "category_id").unwrap_or("22"),
    });
    if let Some(lang) = opt_str(o, "language") {
        snippet["defaultLanguage"] = json!(lang);
        snippet["defaultAudioLanguage"] = json!(lang);
    }
    // Since 2026-11-16 `hasPaidProductPlacement` no longer defaults to false: always declare it explicitly.
    let paid = opt_bool(o, "paid_product_placement", false);
    json!({ "snippet": snippet, "status": status, "paidProductPlacementDetails": { "hasPaidProductPlacement": paid } })
}

fn uploaded_id(v: &Value) -> PResult<String> {
    v["id"].as_str().map(str::to_owned).ok_or_else(|| PlatformError::retry("YouTube: Upload ohne Video-ID beendet"))
}

/// Uploads the video through a resumable session; a retry continues where the last attempt stopped.
async fn upload(state: &AppState, auth: &ChannelAuth, input: &PublishInput, progress: &mut Value) -> PResult<String> {
    let http = &state.http;
    let size = input.media_size;
    let mut offset = 0u64;

    if let Some(session) = progress["upload_url"].as_str().map(str::to_owned) {
        let resp = http
            .put(&session)
            .bearer_auth(&auth.access_token)
            .header("Content-Length", "0")
            .header("Content-Range", format!("bytes */{size}"))
            .send()
            .await?;
        match resp.status().as_u16() {
            200 | 201 => return uploaded_id(&resp.json().await?),
            // Server trouble: keep the session and try again later.
            500 | 502 | 503 | 504 => return Err(PlatformError::retry(format!("YouTube antwortet mit {}", resp.status().as_u16()))),
            308 => {
                offset = resp
                    .headers()
                    .get("Range")
                    .and_then(|r| r.to_str().ok())
                    .and_then(|r| r.rsplit('-').next())
                    .and_then(|end| end.parse::<u64>().ok())
                    .map_or(0, |end| end + 1);
            }
            // 404 = session expired; any other answer: start a new session from the beginning.
            _ => {
                progress.as_object_mut().map(|o| o.remove("upload_url"));
            }
        }
    }

    if progress["upload_url"].is_null() {
        let body = video_resource(input);
        let part = "snippet,status,paidProductPlacementDetails";
        let notify = opt_bool(&input.options, "notify_subscribers", true).to_string();
        let resp = http
            .post(upload_api(state, "videos"))
            .query(&[("uploadType", "resumable"), ("part", part), ("notifySubscribers", notify.as_str())])
            .bearer_auth(&auth.access_token)
            .header("X-Upload-Content-Length", size.to_string())
            .header("X-Upload-Content-Type", &input.media_type)
            .json(&body)
            .send()
            .await?;
        let resp = check(P, resp).await?;
        let session = resp
            .headers()
            .get("Location")
            .and_then(|l| l.to_str().ok())
            .ok_or_else(|| PlatformError::retry("YouTube: keine Upload-Session erhalten"))?
            .to_owned();
        progress["upload_url"] = json!(session);
        crate::scheduler::save_progress(state, input, progress).await?;
        offset = 0;
    }

    let session = progress["upload_url"].as_str().unwrap_or_default().to_owned();
    let stream = crate::storage::stream_from(state.store.as_ref(), &input.media_key, offset).await?;
    let mut req = http
        .put(&session)
        .timeout(super::upload_timeout(size - offset))
        .bearer_auth(&auth.access_token)
        .header("Content-Type", &input.media_type)
        .header("Content-Length", (size - offset).to_string())
        .body(reqwest::Body::wrap_stream(stream));
    if offset > 0 {
        req = req.header("Content-Range", format!("bytes {offset}-{}/{size}", size - 1));
    }
    let resp = check(P, req.send().await?).await?;
    uploaded_id(&resp.json().await?)
}

/// `size` and `content_type` of a stored media file, looked up by its storage key.
async fn media_meta(state: &AppState, key: &str) -> PResult<Option<(i64, String)>> {
    Ok(sqlx::query_as("select size, content_type from media where storage_key = $1 and deleted_at is null")
        .bind(key)
        .fetch_optional(&state.db)
        .await
        .map_err(crate::error::AppError::from)?)
}

/// YouTube's processing state of a video (`processing`, `succeeded`, `failed`, `terminated`).
async fn processing_status(state: &AppState, auth: &ChannelAuth, video_id: &str) -> PResult<Option<String>> {
    let v = super::json(
        P,
        state
            .http
            .get(api(state, "videos"))
            .query(&[("part", "processingDetails"), ("id", video_id)])
            .bearer_auth(&auth.access_token)
            .send()
            .await?,
    )
    .await?;
    Ok(v["items"].get(0).and_then(|i| i["processingDetails"]["processingStatus"].as_str()).map(str::to_owned))
}

fn warn(progress: &mut Value, message: String) {
    if !progress["warnings"].is_array() {
        progress["warnings"] = json!([]);
    }
    progress["warnings"].as_array_mut().unwrap().push(json!(message));
}

pub async fn publish(state: &AppState, auth: &ChannelAuth, input: &PublishInput) -> PResult<Outcome> {
    let mut progress = if input.progress.is_object() { input.progress.clone() } else { json!({}) };
    let http = &state.http;

    let video_id = match progress["video_id"].as_str() {
        Some(id) => id.to_owned(),
        None => {
            let id = upload(state, auth, input, &mut progress).await?;
            progress["video_id"] = json!(id);
            progress.as_object_mut().map(|o| o.remove("upload_url"));
            crate::scheduler::save_progress(state, input, &progress).await?;
            id
        }
    };

    if let Some((key, content_type)) = &input.cover_image
        && progress["thumbnail_done"].is_null()
    {
        // thumbnails.set for Shorts only takes effect once processing has finished, so wait for it (bounded).
        if progress["thumbnail_wait_since"].is_null() {
            progress["thumbnail_wait_since"] = json!(Utc::now());
        }
        let since: Option<DateTime<Utc>> = serde_json::from_value(progress["thumbnail_wait_since"].clone()).ok();
        let waited_enough = since.is_some_and(|s| Utc::now() - s > Duration::hours(MAX_THUMBNAIL_WAIT));
        if !waited_enough && processing_status(state, auth, &video_id).await?.as_deref() == Some("processing") {
            crate::scheduler::save_progress(state, input, &progress).await?;
            return Ok(Outcome::Pending {
                progress,
                status: "processing",
                at: Utc::now() + Duration::seconds(60),
                remote_id: Some(video_id.clone()),
                remote_url: Some(watch_url(&video_id)),
            });
        }
        match media_meta(state, key).await? {
            Some((size, stored_type)) if size <= MAX_THUMBNAIL_BYTES && matches!(stored_type.as_str(), "image/jpeg" | "image/png") => {
                let stream = crate::storage::stream_from(state.store.as_ref(), key, 0).await?;
                let resp = http
                    .post(upload_api(state, "thumbnails/set"))
                    .timeout(super::upload_timeout(size as u64))
                    .query(&[("videoId", video_id.as_str()), ("uploadType", "media")])
                    .bearer_auth(&auth.access_token)
                    .header("Content-Type", content_type)
                    .header("Content-Length", size.to_string())
                    .body(reqwest::Body::wrap_stream(stream))
                    .send()
                    .await?;
                if let Err(e) = check(P, resp).await {
                    if e.retryable {
                        return Err(e);
                    }
                    warn(&mut progress, format!("Thumbnail nicht gesetzt: {}", e.message));
                }
            }
            Some(_) => warn(&mut progress, "Thumbnail nicht gesetzt: nur JPEG oder PNG bis 50 MB erlaubt".into()),
            None => warn(&mut progress, "Thumbnail nicht gesetzt: Bilddatei nicht gefunden".into()),
        }
        progress["thumbnail_done"] = json!(true);
        crate::scheduler::save_progress(state, input, &progress).await?;
    }

    if let Some(playlist) = opt_str(&input.options, "playlist_id")
        && progress["playlist_done"].is_null()
    {
        let resp = http
            .post(api(state, "playlistItems"))
            .query(&[("part", "snippet")])
            .bearer_auth(&auth.access_token)
            .json(&json!({ "snippet": { "playlistId": playlist, "resourceId": { "kind": "youtube#video", "videoId": video_id } } }))
            .send()
            .await?;
        if let Err(e) = check(P, resp).await {
            if e.retryable {
                return Err(e);
            }
            warn(&mut progress, format!("Nicht zur Playlist hinzugefügt: {}", e.message));
        }
        progress["playlist_done"] = json!(true);
        crate::scheduler::save_progress(state, input, &progress).await?;
    }

    let captions = input.options.get("captions").and_then(Value::as_array).cloned().unwrap_or_default();
    for caption in captions {
        let Some(media_id) = caption["media_id"].as_str() else { continue };
        let done = progress["captions_done"].as_array().is_some_and(|a| a.iter().any(|d| d.as_str() == Some(media_id)));
        if done {
            continue;
        }
        let key: Option<(String, i64)> = sqlx::query_as("select storage_key, size from media where id = $1::uuid and deleted_at is null")
            .bind(media_id)
            .fetch_optional(&state.db)
            .await
            .map_err(crate::error::AppError::from)?;
        if let Some((_, size)) = key.as_ref().filter(|(_, size)| *size > MAX_CAPTION_BYTES) {
            warn(&mut progress, format!("Untertitel nicht hochgeladen: Datei zu groß ({} KB, höchstens 1 MB)", size / 1024));
        } else if let Some((key, _)) = key {
            let file = crate::storage::get_bytes(state.store.as_ref(), &key).await?;
            // snippet.name is required (may be empty) and limited to 150 characters.
            let name: String = caption["name"].as_str().unwrap_or("").chars().take(150).collect();
            let meta = json!({ "snippet": {
                "videoId": video_id,
                "language": caption["language"].as_str().unwrap_or("de"),
                "name": name,
            }});
            let boundary = format!("fanout{}", uuid::Uuid::new_v4().simple());
            let mut body = format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
            body.extend_from_slice(&file);
            body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
            let resp = http
                .post(upload_api(state, "captions"))
                .query(&[("part", "snippet"), ("uploadType", "multipart")])
                .bearer_auth(&auth.access_token)
                .header("Content-Type", format!("multipart/related; boundary={boundary}"))
                .body(body)
                .send()
                .await?;
            if let Err(e) = check(P, resp).await {
                if e.retryable {
                    return Err(e);
                }
                warn(&mut progress, format!("Untertitel nicht hochgeladen: {}", e.message));
            }
        }
        if !progress["captions_done"].is_array() {
            progress["captions_done"] = json!([]);
        }
        progress["captions_done"].as_array_mut().unwrap().push(json!(media_id));
        crate::scheduler::save_progress(state, input, &progress).await?;
    }

    // Release: either it went live right away, YouTube releases it via publishAt, or we switch it at the time.
    if !releases_now(input.publish_at) {
        return Ok(Outcome::Pending {
            progress,
            status: "scheduled",
            at: input.publish_at,
            remote_id: Some(video_id.clone()),
            remote_url: Some(watch_url(&video_id)),
        });
    }
    let privacy = opt_str(&input.options, "privacy").unwrap_or("public");
    if privacy != "public" && input.progress["video_id"].is_string() {
        // It was uploaded as private for a later release that YouTube cannot do itself (unlisted/private).
        set_privacy(state, auth, &video_id, privacy).await?;
    }
    Ok(Outcome::Done { remote_id: video_id.clone(), remote_url: Some(watch_url(&video_id)) })
}

/// Changes a video's visibility, keeping its other status fields.
pub async fn set_privacy(state: &AppState, auth: &ChannelAuth, video_id: &str, privacy: &str) -> PResult<()> {
    let current = super::json(
        P,
        state.http.get(api(state, "videos")).query(&[("part", "status"), ("id", video_id)]).bearer_auth(&auth.access_token).send().await?,
    )
    .await?;
    let mut status = current["items"]
        .get(0)
        .map(|i| i["status"].clone())
        .ok_or_else(|| PlatformError::fatal("YouTube: Video nicht gefunden"))?;
    // videos.update clears every omitted status field except selfDeclaredMadeForKids/containsSyntheticMedia,
    // so the current embeddable/license/publicStatsViewable are sent back; read-only fields are dropped.
    status["privacyStatus"] = json!(privacy);
    if let Some(o) = status.as_object_mut() {
        o.remove("publishAt");
        o.remove("uploadStatus");
        o.remove("failureReason");
        o.remove("rejectionReason");
        o.remove("madeForKids");
    }
    let resp = state
        .http
        .put(api(state, "videos"))
        .query(&[("part", "status")])
        .bearer_auth(&auth.access_token)
        .json(&json!({ "id": video_id, "status": status }))
        .send()
        .await?;
    check(P, resp).await?;
    Ok(())
}

/// Deletes a video (videos.delete, 50 quota units). A video that is already gone counts as deleted.
pub async fn delete_video(state: &AppState, auth: &ChannelAuth, video_id: &str) -> PResult<()> {
    let resp = state.http.delete(api(state, "videos")).query(&[("id", video_id)]).bearer_auth(&auth.access_token).send().await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(());
    }
    check(P, resp).await?;
    Ok(())
}

pub async fn playlists(state: &AppState, auth: &ChannelAuth) -> PResult<Vec<(String, String)>> {
    let v = super::json(
        P,
        state
            .http
            .get(api(state, "playlists"))
            .query(&[("part", "snippet"), ("mine", "true"), ("maxResults", "50")])
            .bearer_auth(&auth.access_token)
            .send()
            .await?,
    )
    .await?;
    Ok(v["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|i| Some((i["id"].as_str()?.to_owned(), i["snippet"]["title"].as_str().unwrap_or("").to_owned())))
                .collect()
        })
        .unwrap_or_default())
}

fn num(v: &Value) -> i64 {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_i64()).unwrap_or(0)
}

async fn report(state: &AppState, auth: &ChannelAuth, params: &[(&str, String)]) -> PResult<Value> {
    super::json(P, state.http.get(&state.cfg.endpoints.youtube_analytics).query(params).bearer_auth(&auth.access_token).send().await?).await
}

fn apply_analytics(m: &mut Metrics, minutes: &Value, avg: &Value, shares: &Value) {
    m.watch_time_minutes = minutes.as_f64();
    m.avg_view_duration_s = avg.as_f64();
    m.shares = shares.as_i64().or_else(|| shares.as_f64().map(|f| f as i64)).unwrap_or(0);
}

/// Watch time and shares from the YouTube Analytics API. The documented "top videos" report
/// (dimension `video`, `sort` + `maxResults` ≤ 200 required, no `video` filter) covers the busiest videos;
/// the rest are queried one by one with the basic per-video report (`filters=video==ID`, no dimension).
async fn analytics(state: &AppState, auth: &ChannelAuth, out: &mut HashMap<String, Metrics>, since: DateTime<Utc>) -> PResult<()> {
    const METRICS: &str = "estimatedMinutesWatched,averageViewDuration,shares";
    let range = [
        ("ids", "channel==MINE".to_owned()),
        ("startDate", since.format("%Y-%m-%d").to_string()),
        ("endDate", Utc::now().format("%Y-%m-%d").to_string()),
        ("metrics", METRICS.to_owned()),
    ];
    let mut top = range.to_vec();
    top.extend([("dimensions", "video".to_owned()), ("sort", "-estimatedMinutesWatched".to_owned()), ("maxResults", "200".to_owned())]);
    let mut missing: Vec<String> = out.keys().cloned().collect();
    let r = report(state, auth, &top).await?;
    for row in r["rows"].as_array().into_iter().flatten() {
        if let Some(m) = row[0].as_str().and_then(|id| out.get_mut(id)) {
            apply_analytics(m, &row[1], &row[2], &row[3]);
            missing.retain(|id| Some(id.as_str()) != row[0].as_str());
        }
    }
    for id in missing {
        let mut single = range.to_vec();
        single.push(("filters", format!("video=={id}")));
        let r = report(state, auth, &single).await?;
        if let (Some(row), Some(m)) = (r["rows"].get(0), out.get_mut(&id)) {
            apply_analytics(m, &row[0], &row[1], &row[2]);
        }
    }
    Ok(())
}

/// Statistics for the given videos (videos.list, 50 per call), plus watch time and shares from the Analytics API where available.
pub async fn metrics(state: &AppState, auth: &ChannelAuth, ids: &[String], since: DateTime<Utc>) -> PResult<HashMap<String, Metrics>> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(50) {
        let v = super::json(
            P,
            state
                .http
                .get(api(state, "videos"))
                .query(&[("part", "statistics"), ("id", &chunk.join(","))])
                .bearer_auth(&auth.access_token)
                .send()
                .await?,
        )
        .await?;
        for item in v["items"].as_array().into_iter().flatten() {
            let s = &item["statistics"];
            out.insert(
                item["id"].as_str().unwrap_or_default().to_owned(),
                Metrics { views: num(&s["viewCount"]), likes: num(&s["likeCount"]), comments: num(&s["commentCount"]), ..Default::default() },
            );
        }
    }
    if !out.is_empty()
        && let Err(e) = analytics(state, auth, &mut out, since).await
    {
        tracing::warn!(error = %e, "youtube analytics report failed");
    }
    Ok(out)
}

pub async fn followers(state: &AppState, auth: &ChannelAuth) -> PResult<Option<i64>> {
    let v = super::json(
        P,
        state.http.get(api(state, "channels")).query(&[("part", "statistics"), ("mine", "true")]).bearer_auth(&auth.access_token).send().await?,
    )
    .await?;
    Ok(v["items"].get(0).map(|i| num(&i["statistics"]["subscriberCount"])))
}

/// Audience retention curve and traffic sources of one video.
pub async fn details(state: &AppState, auth: &ChannelAuth, video_id: &str, since: DateTime<Utc>) -> PResult<(Vec<(f64, f64)>, Vec<(String, i64)>)> {
    let base = |metrics: &str, dims: &str| {
        vec![
            ("ids", "channel==MINE".to_owned()),
            ("startDate", since.format("%Y-%m-%d").to_string()),
            ("endDate", Utc::now().format("%Y-%m-%d").to_string()),
            ("metrics", metrics.to_owned()),
            ("dimensions", dims.to_owned()),
            ("filters", format!("video=={video_id}")),
        ]
    };
    let retention = report(state, auth, &base("audienceWatchRatio", "elapsedVideoTimeRatio")).await?;
    let mut traffic_params = base("views", "insightTrafficSourceType");
    traffic_params.push(("sort", "-views".to_owned()));
    let traffic = report(state, auth, &traffic_params).await?;
    let retention = retention["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| Some((r[0].as_f64()?, r[1].as_f64()?)))
        .collect();
    let traffic = traffic["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| Some((r[0].as_str()?.to_owned(), r[1].as_i64().or_else(|| r[1].as_f64().map(|f| f as i64))?)))
        .collect();
    Ok((retention, traffic))
}

// ---------- comments (first comment, inbox) – each write costs 50 quota units, each list page 1 ----------

/// Posts a top-level comment as the channel (commentThreads.insert, 50 units). Returns the thread id.
pub async fn insert_comment(state: &AppState, auth: &ChannelAuth, video_id: &str, text: &str) -> PResult<String> {
    let body = json!({ "snippet": {
        "channelId": auth.external_id,
        "videoId": video_id,
        "topLevelComment": { "snippet": { "textOriginal": text.chars().take(10_000).collect::<String>() } },
    }});
    let v = super::json(P, state.http.post(api(state, "commentThreads")).query(&[("part", "snippet")]).bearer_auth(&auth.access_token).json(&body).send().await?)
        .await?;
    v["id"].as_str().map(str::to_owned).ok_or_else(|| PlatformError::retry("YouTube: keine Kommentar-ID"))
}

/// Replies to a top-level comment (comments.insert with parentId, 50 units).
pub async fn reply(state: &AppState, auth: &ChannelAuth, parent_id: &str, text: &str) -> PResult<String> {
    let body = json!({ "snippet": { "parentId": parent_id, "textOriginal": text.chars().take(10_000).collect::<String>() } });
    let v = super::json(P, state.http.post(api(state, "comments")).query(&[("part", "snippet")]).bearer_auth(&auth.access_token).json(&body).send().await?)
        .await?;
    v["id"].as_str().map(str::to_owned).ok_or_else(|| PlatformError::retry("YouTube: keine Kommentar-ID"))
}

/// Hides (`rejected`) or shows (`published`) a comment on the channel's videos (comments.setModerationStatus, 50 units).
pub async fn moderate(state: &AppState, auth: &ChannelAuth, comment_id: &str, hidden: bool) -> PResult<()> {
    let status = if hidden { "rejected" } else { "published" };
    let resp = state
        .http
        .post(api(state, "comments/setModerationStatus"))
        .query(&[("id", comment_id), ("moderationStatus", status)])
        .bearer_auth(&auth.access_token)
        .header("Content-Length", "0")
        .send()
        .await?;
    check(P, resp).await?;
    Ok(())
}

/// Deletes a comment (comments.delete, 50 units). YouTube only allows this for the channel's own comments;
/// other people's comments can only be hidden.
pub async fn delete_comment(state: &AppState, auth: &ChannelAuth, comment_id: &str) -> PResult<()> {
    let resp = state.http.delete(api(state, "comments")).query(&[("id", comment_id)]).bearer_auth(&auth.access_token).send().await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(());
    }
    check(P, resp).await?;
    Ok(())
}

/// One page (≤ 100) of the newest comment threads on all of the channel's videos
/// (commentThreads.list with allThreadsRelatedToChannelId, 1 unit).
pub async fn comment_threads(state: &AppState, auth: &ChannelAuth, page: Option<&str>) -> PResult<(Vec<super::RemoteComment>, Option<String>)> {
    let mut query = vec![
        ("part", "snippet,replies".to_owned()),
        ("allThreadsRelatedToChannelId", auth.external_id.clone()),
        ("maxResults", "100".to_owned()),
        ("order", "time".to_owned()),
        ("textFormat", "plainText".to_owned()),
    ];
    if let Some(p) = page {
        query.push(("pageToken", p.to_owned()));
    }
    let v = super::json(P, state.http.get(api(state, "commentThreads")).query(&query).bearer_auth(&auth.access_token).send().await?).await?;
    let own = auth.external_id.as_str();
    let list = v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let top = &t["snippet"]["topLevelComment"]["snippet"];
            let replies = t["replies"]["comments"].as_array();
            Some(super::RemoteComment {
                remote_id: t["id"].as_str()?.to_owned(),
                media_id: t["snippet"]["videoId"].as_str().or_else(|| top["videoId"].as_str())?.to_owned(),
                author_name: top["authorDisplayName"].as_str().unwrap_or("").to_owned(),
                own: top["authorChannelId"]["value"].as_str() == Some(own),
                text: top["textDisplay"].as_str().unwrap_or("").to_owned(),
                like_count: top["likeCount"].as_i64().unwrap_or(0),
                reply_count: t["snippet"]["totalReplyCount"].as_i64().unwrap_or(0),
                published_at: top["publishedAt"].as_str().and_then(super::parse_time).unwrap_or_else(Utc::now),
                answered: replies.is_some_and(|r| r.iter().any(|c| c["snippet"]["authorChannelId"]["value"].as_str() == Some(own))),
                hidden: false,
            })
        })
        .collect();
    Ok((list, v["nextPageToken"].as_str().map(str::to_owned)))
}

// ---------- A/B tests: title and thumbnail ----------

/// Public view counters (videos.list statistics, 1 unit per 50 videos).
pub async fn view_counts(state: &AppState, auth: &ChannelAuth, ids: &[String]) -> PResult<HashMap<String, i64>> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(50) {
        let v = super::json(
            P,
            state.http.get(api(state, "videos")).query(&[("part", "statistics"), ("id", &chunk.join(","))]).bearer_auth(&auth.access_token).send().await?,
        )
        .await?;
        for item in v["items"].as_array().into_iter().flatten() {
            if let Some(id) = item["id"].as_str() {
                out.insert(id.to_owned(), num(&item["statistics"]["viewCount"]));
            }
        }
    }
    Ok(out)
}

/// The current title of a video.
pub async fn title(state: &AppState, auth: &ChannelAuth, video_id: &str) -> PResult<String> {
    let v = super::json(P, state.http.get(api(state, "videos")).query(&[("part", "snippet"), ("id", video_id)]).bearer_auth(&auth.access_token).send().await?)
        .await?;
    v["items"][0]["snippet"]["title"].as_str().map(str::to_owned).ok_or_else(|| PlatformError::fatal("YouTube: Video nicht gefunden"))
}

/// Changes only the title (videos.update part=snippet, 50 units + 1 for reading). The snippet is sent back
/// complete, because videos.update clears omitted snippet fields (description, tags, category).
pub async fn set_title(state: &AppState, auth: &ChannelAuth, video_id: &str, title: &str) -> PResult<()> {
    let v = super::json(P, state.http.get(api(state, "videos")).query(&[("part", "snippet"), ("id", video_id)]).bearer_auth(&auth.access_token).send().await?)
        .await?;
    let mut snippet = v["items"].get(0).map(|i| i["snippet"].clone()).ok_or_else(|| PlatformError::fatal("YouTube: Video nicht gefunden"))?;
    snippet["title"] = json!(clean(title).chars().take(100).collect::<String>());
    if let Some(o) = snippet.as_object_mut() {
        for read_only in ["thumbnails", "channelId", "channelTitle", "publishedAt", "liveBroadcastContent", "localized"] {
            o.remove(read_only);
        }
    }
    let resp = state
        .http
        .put(api(state, "videos"))
        .query(&[("part", "snippet")])
        .bearer_auth(&auth.access_token)
        .json(&json!({ "id": video_id, "snippet": snippet }))
        .send()
        .await?;
    check(P, resp).await?;
    Ok(())
}

/// Uploads a custom thumbnail (thumbnails.set, 50 units). YouTube takes JPEG or PNG up to 50 MB, and the
/// channel needs custom thumbnails enabled (verified account).
pub async fn set_thumbnail(state: &AppState, auth: &ChannelAuth, video_id: &str, key: &str) -> PResult<()> {
    let (size, content_type) =
        media_meta(state, key).await?.ok_or_else(|| PlatformError::fatal("Thumbnail nicht gesetzt: Bilddatei nicht gefunden"))?;
    if size > MAX_THUMBNAIL_BYTES || !matches!(content_type.as_str(), "image/jpeg" | "image/png") {
        return Err(PlatformError::fatal("Thumbnail nicht gesetzt: nur JPEG oder PNG bis 50 MB erlaubt"));
    }
    let stream = crate::storage::stream_from(state.store.as_ref(), key, 0).await?;
    let resp = state
        .http
        .post(upload_api(state, "thumbnails/set"))
        .timeout(super::upload_timeout(size as u64))
        .query(&[("videoId", video_id), ("uploadType", "media")])
        .bearer_auth(&auth.access_token)
        .header("Content-Type", content_type)
        .header("Content-Length", size.to_string())
        .body(reqwest::Body::wrap_stream(stream))
        .send()
        .await?;
    check(P, resp).await?;
    Ok(())
}

// ---------- trend radar ----------

/// A video sampled for the trend radar.
#[derive(Debug, Clone)]
pub struct TrendVideo {
    pub video_id: String,
    pub title: String,
    pub channel_title: String,
    pub tags: Vec<String>,
    pub views: i64,
    pub published_at: Option<DateTime<Utc>>,
}

fn trend_videos(v: &Value) -> Vec<TrendVideo> {
    v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let s = &i["snippet"];
            Some(TrendVideo {
                video_id: i["id"].as_str()?.to_owned(),
                title: s["title"].as_str().unwrap_or("").to_owned(),
                channel_title: s["channelTitle"].as_str().unwrap_or("").to_owned(),
                tags: s["tags"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
                views: num(&i["statistics"]["viewCount"]),
                published_at: s["publishedAt"].as_str().and_then(super::parse_time),
            })
        })
        .collect()
}

/// The "most popular" chart of a region, optionally of one category (videos.list chart=mostPopular, 1 unit).
pub async fn most_popular(state: &AppState, auth: &ChannelAuth, region: &str, category: Option<&str>) -> PResult<Vec<TrendVideo>> {
    let mut query = vec![("part", "snippet,statistics"), ("chart", "mostPopular"), ("regionCode", region), ("maxResults", "50")];
    if let Some(c) = category {
        query.push(("videoCategoryId", c));
    }
    let v = super::json(P, state.http.get(api(state, "videos")).query(&query).bearer_auth(&auth.access_token).send().await?).await?;
    Ok(trend_videos(&v))
}

/// The most viewed recent videos for a keyword: search.list (100 units!) plus videos.list for the numbers (1 unit).
pub async fn search_recent(state: &AppState, auth: &ChannelAuth, keyword: &str, region: &str, since: DateTime<Utc>) -> PResult<Vec<TrendVideo>> {
    let after = since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let v = super::json(
        P,
        state
            .http
            .get(api(state, "search"))
            .query(&[
                ("part", "id"),
                ("type", "video"),
                ("q", keyword),
                ("regionCode", region),
                ("order", "viewCount"),
                ("publishedAfter", after.as_str()),
                ("maxResults", "25"),
            ])
            .bearer_auth(&auth.access_token)
            .send()
            .await?,
    )
    .await?;
    let ids: Vec<&str> = v["items"].as_array().into_iter().flatten().filter_map(|i| i["id"]["videoId"].as_str()).collect();
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let details = super::json(
        P,
        state.http.get(api(state, "videos")).query(&[("part", "snippet,statistics"), ("id", &ids.join(","))]).bearer_auth(&auth.access_token).send().await?,
    )
    .await?;
    Ok(trend_videos(&details))
}

/// Audience retention of one video: for each point of the video (ratio 0.01 … 1.0) the share of views still
/// watching (`audienceWatchRatio`, can exceed 1 on rewatched parts) and how that compares to similar
/// YouTube videos (`relativeRetentionPerformance`, 0 … 1, 0.5 = typical).
pub async fn retention(state: &AppState, auth: &ChannelAuth, video_id: &str, since: DateTime<Utc>) -> PResult<Vec<(f64, f64, Option<f64>)>> {
    let r = report(
        state,
        auth,
        &[
            ("ids", "channel==MINE".to_owned()),
            ("startDate", since.format("%Y-%m-%d").to_string()),
            ("endDate", Utc::now().format("%Y-%m-%d").to_string()),
            ("metrics", "audienceWatchRatio,relativeRetentionPerformance".to_owned()),
            ("dimensions", "elapsedVideoTimeRatio".to_owned()),
            ("filters", format!("video=={video_id}")),
            ("sort", "elapsedVideoTimeRatio".to_owned()),
        ],
    )
    .await?;
    Ok(r["rows"].as_array().into_iter().flatten().filter_map(|row| Some((row[0].as_f64()?, row[1].as_f64()?, row[2].as_f64()))).collect())
}

#[cfg(test)]
mod tests {
    use super::{clean, limit_tags, truncate_bytes};

    #[test]
    fn text_limits() {
        assert_eq!(clean("a <b> c"), "a b c");
        assert_eq!(truncate_bytes("äöü", 3), "ä");
        let tags = limit_tags(vec!["x".repeat(300), "two words".into(), "y".repeat(200)]);
        assert_eq!(tags, vec!["x".repeat(300), "two words".to_owned()]);
    }
}
