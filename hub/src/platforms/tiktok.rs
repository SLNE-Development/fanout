//! TikTok Content Posting API (Direct Post) + Display API.

use std::collections::HashMap;

use chrono::{Duration, Utc};
use serde_json::{Value, json};

use super::{Account, ChannelAuth, Metrics, Outcome, PResult, Platform, PlatformError, PublishInput, TokenSet, caption, check};
use super::{expires_in, opt_bool, opt_str};
use super::OAuthApp;
use crate::state::AppState;

const P: Platform = Platform::TikTok;
const AUTH_URL: &str = "https://www.tiktok.com/v2/auth/authorize/";
pub const API: &str = "https://open.tiktokapis.com/v2";
/// Direct Post needs `video.publish` only (`video.upload` is the inbox/draft flow, which the Hub does not use).
pub const SCOPES: &str = "user.info.basic,user.info.profile,user.info.stats,video.publish,video.list";

/// Chunk size for FILE_UPLOAD: chunks must be 5–64 MB, files up to 64 MB may go in one piece and
/// the last chunk absorbs the remainder (up to 128 MB); at most 1000 chunks.
const CHUNK: u64 = 10 * 1024 * 1024;
const MAX_SINGLE: u64 = 64 * 1024 * 1024;
/// TikTok caption limit, counted in UTF-16 code units.
const MAX_TITLE_UTF16: usize = 2200;
/// Photo post limits, in UTF-16 code units.
const MAX_PHOTO_TITLE_UTF16: usize = 90;
const MAX_PHOTO_DESCRIPTION_UTF16: usize = 4000;
/// Attempts per chunk on 5xx / network errors (TikTok: "retry the same chunk").
const CHUNK_ATTEMPTS: u32 = 3;

/// German text for TikTok error codes worth explaining to the user.
pub fn hint(code: &str) -> Option<&'static str> {
    Some(match code {
        "unaudited_client_can_only_post_to_private_accounts" => {
            "Die TikTok-App ist noch nicht geprüft (Audit) – sie darf nur auf private Konten bzw. mit Sichtbarkeit \"Nur ich\" posten"
        }
        "privacy_level_option_mismatch" => "Die gewählte Sichtbarkeit ist für dieses TikTok-Konto nicht erlaubt",
        "spam_risk_too_many_posts" => "Das tägliche Post-Limit dieses TikTok-Kontos ist erreicht",
        "spam_risk_user_banned_from_posting" => "Dieses TikTok-Konto ist für das Posten gesperrt",
        "reached_active_user_cap" => "Das tägliche Nutzerlimit der TikTok-App ist erreicht",
        "url_ownership_unverified" => {
            "Die Medien-URL gehört zu keiner bei TikTok verifizierten Domain – im TikTok-Developer-Portal die Domain oder den URL-Präfix der Hub-Adresse verifizieren (siehe Plattform-Setup)"
        }
        "access_token_invalid" => "Das TikTok-Token ist ungültig oder abgelaufen – bitte den Kanal neu verbinden",
        "scope_not_authorized" => "Dem TikTok-Kanal fehlt eine Berechtigung – bitte den Kanal neu verbinden",
        _ => return None,
    })
}

/// Cuts `text` to at most `max` UTF-16 code units without splitting a character.
fn truncate_utf16(text: &str, max: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= max
        })
        .collect()
}

/// Open API URL for calls on behalf of a channel (host overridable for tests).
fn api(state: &AppState, path: &str) -> String {
    format!("{}/{path}", state.cfg.endpoints.tiktok_api)
}

pub fn authorize_url(app: &OAuthApp, redirect_uri: &str, state: &str) -> String {
    let mut url = url::Url::parse(AUTH_URL).expect("static url");
    url.query_pairs_mut()
        .append_pair("client_key", &app.client_id)
        .append_pair("scope", SCOPES)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("state", state);
    url.to_string()
}

fn tokens(v: &Value) -> PResult<TokenSet> {
    let access_token = v["access_token"].as_str().ok_or_else(|| PlatformError::fatal("TikTok: kein access_token"))?.to_owned();
    Ok(TokenSet {
        access_token,
        refresh_token: v["refresh_token"].as_str().map(str::to_owned),
        expires_at: expires_in(v, "expires_in"),
        refresh_expires_at: expires_in(v, "refresh_expires_in"),
        scopes: v["scope"].as_str().unwrap_or(SCOPES).split(',').map(str::to_owned).collect(),
    })
}

pub async fn exchange(http: &reqwest::Client, app: &OAuthApp, redirect: &str, code: &str) -> PResult<(TokenSet, Account)> {
    let resp = http
        .post(format!("{API}/oauth/token/"))
        .form(&[
            ("client_key", app.client_id.as_str()),
            ("client_secret", app.client_secret.as_str()),
            ("code", code),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect),
        ])
        .send()
        .await?;
    let v = super::json(P, resp).await?;
    let set = tokens(&v)?;
    let info = super::json(
        P,
        http.get(format!("{API}/user/info/"))
            .query(&[("fields", "open_id,display_name,username")])
            .bearer_auth(&set.access_token)
            .send()
            .await?,
    )
    .await?;
    let user = &info["data"]["user"];
    let display_name = match user["username"].as_str().filter(|u| !u.is_empty()) {
        Some(u) => format!("@{u}"),
        None => user["display_name"].as_str().unwrap_or("TikTok-Konto").to_owned(),
    };
    let external_id = v["open_id"].as_str().or_else(|| user["open_id"].as_str()).unwrap_or_default().to_owned();
    Ok((set, Account { external_id, display_name }))
}

pub async fn refresh(http: &reqwest::Client, app: &OAuthApp, refresh_token: &str) -> PResult<TokenSet> {
    let resp = http
        .post(format!("{API}/oauth/token/"))
        .form(&[
            ("client_key", app.client_id.as_str()),
            ("client_secret", app.client_secret.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
        ])
        .send()
        .await?;
    tokens(&super::json(P, resp).await?)
}

pub async fn creator_info(state: &AppState, auth: &ChannelAuth) -> PResult<Value> {
    let v = super::json(
        P,
        state.http.post(api(state, "post/publish/creator_info/query/")).bearer_auth(&auth.access_token).json(&json!({})).send().await?,
    )
    .await?;
    Ok(v["data"].clone())
}

/// `(chunk_size, chunk_count)` following TikTok's rules: files up to 64 MB (and all under 5 MB) go in one
/// piece with `chunk_size` = file size; larger ones in 10 MB chunks, `total_chunk_count` = size / chunk_size
/// rounded down, the last chunk carrying the remainder.
pub fn chunking(size: u64) -> (u64, u64) {
    if size <= MAX_SINGLE {
        (size, 1)
    } else {
        (CHUNK, size / CHUNK)
    }
}

fn clear_upload(progress: &mut Value) {
    if let Some(o) = progress.as_object_mut() {
        o.remove("publish_id");
        o.remove("upload_url");
        o.remove("uploaded");
    }
}

async fn upload(state: &AppState, auth: &ChannelAuth, input: &PublishInput, progress: &mut Value) -> PResult<()> {
    let size = input.media_size;
    let (chunk_size, count) = chunking(size);
    let o = &input.options;
    let title = truncate_utf16(&caption(input), MAX_TITLE_UTF16);
    let mut post_info = json!({
        "title": title,
        "privacy_level": opt_str(o, "privacy_level").unwrap_or("SELF_ONLY"),
        "disable_comment": opt_bool(o, "disable_comment", false),
        "disable_duet": opt_bool(o, "disable_duet", false),
        "disable_stitch": opt_bool(o, "disable_stitch", false),
        "brand_content_toggle": opt_bool(o, "brand_content_toggle", false),
        "brand_organic_toggle": opt_bool(o, "brand_organic_toggle", false),
        "is_aigc": opt_bool(o, "is_aigc", false),
    });
    if let Some(time_ms) = input.cover.as_ref().filter(|c| c["kind"] == "frame").and_then(|c| c["time_ms"].as_i64()) {
        post_info["video_cover_timestamp_ms"] = json!(time_ms);
    }
    let init = super::json(
        P,
        state
            .http
            .post(api(state, "post/publish/video/init/"))
            .bearer_auth(&auth.access_token)
            .json(&json!({
                "post_info": post_info,
                "source_info": { "source": "FILE_UPLOAD", "video_size": size, "chunk_size": chunk_size, "total_chunk_count": count },
            }))
            .send()
            .await?,
    )
    .await?;
    let publish_id = init["data"]["publish_id"].as_str().ok_or_else(|| PlatformError::retry("TikTok: keine publish_id"))?.to_owned();
    let upload_url = init["data"]["upload_url"].as_str().ok_or_else(|| PlatformError::retry("TikTok: keine upload_url"))?.to_owned();
    progress["publish_id"] = json!(publish_id);
    crate::scheduler::save_progress(state, input, progress).await?;

    for i in 0..count {
        let start = i * chunk_size;
        let end = if i + 1 == count { size } else { start + chunk_size };
        let bytes = crate::storage::get_range(state.store.as_ref(), &input.media_key, start, end).await?;
        let mut failed = None;
        for _ in 0..CHUNK_ATTEMPTS {
            let resp = state
                .http
                .put(&upload_url)
                .timeout(super::upload_timeout(end - start))
                .header("Content-Type", &input.media_type)
                .header("Content-Length", (end - start).to_string())
                .header("Content-Range", format!("bytes {start}-{}/{size}", end - 1))
                .body(bytes.clone())
                .send()
                .await;
            failed = match resp {
                Ok(r) => check(P, r).await.err(),
                Err(e) => Some(PlatformError::from(e)),
            };
            // 5xx / network: retry the same chunk; 4xx (expired URL, wrong range) cannot be repaired here.
            if !failed.as_ref().is_some_and(|e| e.retryable) {
                break;
            }
        }
        if let Some(mut e) = failed {
            // An interrupted TikTok upload cannot be resumed; the next attempt starts a new one.
            clear_upload(progress);
            crate::scheduler::save_progress(state, input, progress).await?;
            e.retryable = true;
            return Err(e);
        }
    }
    progress["uploaded"] = json!(true);
    crate::scheduler::save_progress(state, input, progress).await?;
    Ok(())
}

/// Photo post (photo carousel) via `/post/publish/content/init/` with `media_type: PHOTO`. TikTok only pulls
/// photos from URLs whose domain or URL prefix is verified for the app (`url_ownership_unverified` otherwise):
/// the Hub hands out its signed `PUBLIC_BASE_URL/public/media/…` URLs.
async fn init_photo(state: &AppState, auth: &ChannelAuth, input: &PublishInput, progress: &mut Value) -> PResult<()> {
    let o = &input.options;
    let title = truncate_utf16(opt_str(o, "title").unwrap_or(&input.title), MAX_PHOTO_TITLE_UTF16);
    let description = truncate_utf16(&caption(input), MAX_PHOTO_DESCRIPTION_UTF16);
    let images: Vec<String> = input.items.iter().map(|i| super::public_media_url(state, &i.media_id.to_string())).collect();
    let cover = o["photo_cover_index"].as_u64().unwrap_or(0).min(images.len().saturating_sub(1) as u64);
    let body = json!({
        "media_type": "PHOTO",
        "post_mode": "DIRECT_POST",
        "is_aigc": opt_bool(o, "is_aigc", false),
        "post_info": {
            "title": title,
            "description": description,
            "privacy_level": opt_str(o, "privacy_level").unwrap_or("SELF_ONLY"),
            "disable_comment": opt_bool(o, "disable_comment", false),
            "auto_add_music": opt_bool(o, "auto_add_music", true),
            "brand_content_toggle": opt_bool(o, "brand_content_toggle", false),
            "brand_organic_toggle": opt_bool(o, "brand_organic_toggle", false),
        },
        "source_info": { "source": "PULL_FROM_URL", "photo_cover_index": cover, "photo_images": images },
    });
    let v = super::json(P, state.http.post(api(state, "post/publish/content/init/")).bearer_auth(&auth.access_token).json(&body).send().await?)
        .await?;
    let publish_id = v["data"]["publish_id"].as_str().ok_or_else(|| PlatformError::retry("TikTok: keine publish_id"))?;
    progress["publish_id"] = json!(publish_id);
    progress["uploaded"] = json!(true);
    crate::scheduler::save_progress(state, input, progress).await?;
    Ok(())
}

pub async fn publish(state: &AppState, auth: &ChannelAuth, input: &PublishInput) -> PResult<Outcome> {
    let mut progress = if input.progress.is_object() { input.progress.clone() } else { json!({}) };
    let photo = input.kind == "gallery";
    if progress["uploaded"].is_null() {
        clear_upload(&mut progress);
        if photo {
            init_photo(state, auth, input, &mut progress).await?;
        } else {
            upload(state, auth, input, &mut progress).await?;
        }
    }
    let publish_id = progress["publish_id"].as_str().unwrap_or_default().to_owned();
    let v = super::json(
        P,
        state
            .http
            .post(api(state, "post/publish/status/fetch/"))
            .bearer_auth(&auth.access_token)
            .json(&json!({ "publish_id": publish_id }))
            .send()
            .await?,
    )
    .await?;
    let data = &v["data"];
    match data["status"].as_str().unwrap_or("") {
        "PUBLISH_COMPLETE" | "SEND_TO_USER_INBOX" => {
            // Sic: TikTok spells the field "publicaly". It is only filled for public posts that passed moderation;
            // otherwise the publish_id stays the remote id.
            let post_id = data["publicaly_available_post_id"]
                .as_array()
                .and_then(|a| a.first())
                .map(|id| id.as_str().map(str::to_owned).unwrap_or_else(|| id.to_string()));
            let url = post_id
                .as_ref()
                .filter(|_| auth.display_name.starts_with('@'))
                .map(|id| format!("https://www.tiktok.com/{}/{}/{id}", auth.display_name, if photo { "photo" } else { "video" }));
            Ok(Outcome::Done { remote_id: post_id.unwrap_or(publish_id), remote_url: url })
        }
        "FAILED" => {
            let reason = data["fail_reason"].as_str().unwrap_or("unbekannter Grund").to_owned();
            if reason == "internal" {
                // TikTok-side error: start over with a new upload on the next attempt.
                clear_upload(&mut progress);
                crate::scheduler::save_progress(state, input, &progress).await?;
                return Err(PlatformError::retry("TikTok: interner Fehler bei der Verarbeitung"));
            }
            Err(PlatformError::fatal(format!("TikTok hat den Post abgelehnt: {}", hint(&reason).unwrap_or(&reason))))
        }
        _ => Ok(Outcome::Pending {
            progress,
            status: "processing",
            at: Utc::now() + Duration::seconds(20),
            remote_id: None,
            remote_url: None,
        }),
    }
}

pub async fn metrics(state: &AppState, auth: &ChannelAuth, ids: &[String]) -> PResult<HashMap<String, Metrics>> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(20) {
        let v = super::json(
            P,
            state
                .http
                .post(api(state, "video/query/"))
                .query(&[("fields", "id,view_count,like_count,comment_count,share_count")])
                .bearer_auth(&auth.access_token)
                .json(&json!({ "filters": { "video_ids": chunk } }))
                .send()
                .await?,
        )
        .await?;
        for video in v["data"]["videos"].as_array().into_iter().flatten() {
            let id = video["id"].as_str().map(str::to_owned).unwrap_or_else(|| video["id"].to_string());
            out.insert(
                id,
                Metrics {
                    views: video["view_count"].as_i64().unwrap_or(0),
                    likes: video["like_count"].as_i64().unwrap_or(0),
                    comments: video["comment_count"].as_i64().unwrap_or(0),
                    shares: video["share_count"].as_i64().unwrap_or(0),
                    ..Default::default()
                },
            );
        }
    }
    Ok(out)
}

pub async fn followers(state: &AppState, auth: &ChannelAuth) -> PResult<Option<i64>> {
    let v = super::json(
        P,
        state.http.get(api(state, "user/info/")).query(&[("fields", "follower_count")]).bearer_auth(&auth.access_token).send().await?,
    )
    .await?;
    Ok(v["data"]["user"]["follower_count"].as_i64())
}

#[cfg(test)]
mod tests {
    use super::chunking;

    #[test]
    fn chunk_rules() {
        const MB: u64 = 1024 * 1024;
        assert_eq!(chunking(3 * MB), (3 * MB, 1));
        assert_eq!(chunking(10 * MB), (10 * MB, 1));
        assert_eq!(chunking(48 * MB), (48 * MB, 1));
        assert_eq!(chunking(64 * MB), (64 * MB, 1));
        // 105 MB → ten 10 MB chunks (rounded down), the last one carries the remaining 15 MB.
        assert_eq!(chunking(105 * MB), (10 * MB, 10));
        // 4 GB stays within 1000 chunks and the last chunk below 128 MB.
        let (size, count) = chunking(4096 * MB);
        assert!(count <= 1000 && 4096 * MB - (count - 1) * size <= 128 * MB);
    }

    #[test]
    fn title_counts_utf16() {
        let text = "😀".repeat(1500); // 3000 UTF-16 units
        let cut = super::truncate_utf16(&text, 2200);
        assert_eq!(cut.encode_utf16().count(), 2200);
        assert_eq!(super::truncate_utf16("abc", 2200), "abc");
    }
}
