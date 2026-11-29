# Fanout Hub – HTTP API

Base URL in development: `http://localhost:8080`. All bodies are JSON (`snake_case`) unless stated otherwise.
Ids are UUID strings, timestamps RFC 3339 UTC strings (`2026-11-27T17:00:00Z`), dates `YYYY-MM-DD`.

## Authentication

- **Studio (desktop)** sends `Authorization: Bearer <token>` (token from `POST /api/auth/login`).
- **Admin UI (browser)** and the **mobile app** (PWA at `/m`, same origin) rely on the `fanout_session` cookie that login sets (HttpOnly, SameSite=Strict).
- Both work on every endpoint. A missing/invalid session → `401`; missing permission → `403`.
- Cookie-authenticated writes (anything but `GET`/`HEAD`/`OPTIONS`) need an `Origin` equal to the origin of `PUBLIC_BASE_URL` (or `Sec-Fetch-Site: same-origin`), otherwise `403`; further origins (e.g. the Vite dev server `http://localhost:5173`) can be allowed via `EXTRA_ALLOWED_ORIGINS` (comma-separated). Bearer requests are not affected.
- **API tokens** (`fanout_…`, see [API tokens](#api-tokens)) work as `Authorization: Bearer` too. Their effective
  permissions are the user's *current* permissions intersected with the token's scopes. Tokens of kind `agent`
  (agent tokens, MCP OAuth tokens) may only *read* the REST API (`GET`/`HEAD`) and upload files (`POST /api/media`,
  `POST /api/assets` and the [upload sessions](#upload-sessions-chunked-resumable) under `/api/uploads`); every change goes through [commands](#commands), so the approval gate cannot be skipped
  (`403` otherwise).

## Errors

Non-2xx responses carry `{ "error": { "code": string, "message": string } }`.
Codes: `validation` (400), `unauthenticated` (401), `forbidden` (403), `not_found` (404), `conflict` (409),
`too_many_attempts` (429), `platform` (502, a YouTube/TikTok/Instagram call failed), `internal` (500).
`message` is German and safe to show to the user.

## Permissions

Global permission keys (also usable per channel, see role assignments):

| Group | Keys |
|---|---|
| Posts | `post.view`, `post.create`, `post.edit.own`, `post.edit.any`, `post.submit`, `post.approve`, `post.publish`, `post.visibility`, `post.delete` |
| Assets | `asset.view`, `asset.upload`, `asset.manage` |
| Analytics | `analytics.view`, `analytics.export`, `abtest.manage` |
| Community | `comment.view`, `comment.moderate`, `trend.view`, `trend.manage` |
| Channels | `channel.view`, `channel.manage` |
| Planning | `planning.manage` (series and calendar entries; seeded for `publisher` and `editor`) |
| Admin | `admin.access`, `user.manage`, `role.manage`, `audit.view`, `integration.manage` (Discord/Slack webhooks; only `admin` by default) |

The built-in role `admin` always has every permission. Built-in roles: `admin`, `publisher`, `editor`, `analyst`, `viewer`.

Post permissions are checked on every channel of the post; a post without channels (a fresh draft) needs them
globally. Exception: on their **own** channel-less draft, authors need `post.create`, `post.edit.own` and
`post.submit` only on some channel (as for creating it), and they see it with `post.view` on some channel. Deleting,
approving or `post.edit.any` on a channel-less post, and anything on someone else's, still need the global grant.

## Shared shapes

```ts
type Platform = 'youtube' | 'tiktok' | 'instagram';
type UserRef = { id: string; name: string; email: string };
type ChannelRef = { id: string; platform: Platform; display_name: string };
type Me = {
  id: string; email: string; name: string;
  permissions: string[];                          // global
  channel_permissions: Record<string, string[]>;  // channel id → effective permissions (global ∪ scoped)
  is_admin: boolean;                              // holds the built-in admin role globally
};
type Media = {
  id: string; filename: string; content_type: string; size: number;
  duration_ms: number | null; width: number | null; height: number | null; created_at: string;
};
```

## Auth

| Method & path | Body → Response |
|---|---|
| `POST /api/auth/login` | `{ email, password }` → `{ token: string, user: Me }`; also sets the cookie. 5 failed attempts per e-mail lock it for 15 min (`429`). Inactive users get `401`. |
| `POST /api/auth/logout` | → `204`, deletes the session and clears the cookie |
| `GET /api/me` | → `Me` |
| `GET /health` | → `{ "status": "ok" }` (no auth) |

## Admin (all need `admin.access` plus the listed permission)

### Users – `user.manage`

```ts
type Assignment = {
  id: string; role: { id: string; key: string; name: string };
  user_id: string | null; group_id: string | null;
  channel: ChannelRef | null;                     // null = all channels
};
type User = {
  id: string; email: string; name: string; is_active: boolean;
  created_at: string; last_login_at: string | null;
  groups: { id: string; name: string }[]; assignments: Assignment[];
};
```

| Method & path | Body → Response |
|---|---|
| `GET /api/admin/users` | → `User[]` |
| `POST /api/admin/users` | `{ name, email, password, group_ids?: string[], role_ids?: string[] }` → `User` (password ≥ 12 chars; roles are assigned for all channels) |
| `PATCH /api/admin/users/:id` | `{ name?, email?, password?, is_active? }` → `User`. Deactivating ends all sessions; you cannot deactivate yourself (`409`). |
| `PUT /api/admin/users/:id/groups` | `{ group_ids: string[] }` → `User` |

### Groups – `user.manage`

```ts
type Group = { id: string; name: string; description: string; members: UserRef[]; assignments: Assignment[] };
```

| Method & path | Body → Response |
|---|---|
| `GET /api/admin/groups` | → `Group[]` |
| `POST /api/admin/groups` | `{ name, description? }` → `Group` |
| `PATCH /api/admin/groups/:id` | `{ name?, description? }` → `Group` |
| `DELETE /api/admin/groups/:id` | → `204` |
| `PUT /api/admin/groups/:id/members` | `{ user_ids: string[] }` → `Group` |

### Role assignments – `user.manage`

| Method & path | Body → Response |
|---|---|
| `POST /api/admin/assignments` | `{ role_id, user_id? , group_id?, channel_id? }` (exactly one of user/group) → `Assignment` |
| `DELETE /api/admin/assignments/:id` | → `204` |

### Roles – read: `admin.access`, write: `role.manage`

```ts
type Role = { id: string; key: string; name: string; is_builtin: boolean; permissions: string[]; assignment_count: number };
```

| Method & path | Body → Response |
|---|---|
| `GET /api/admin/permissions` | → `{ key: string; group: string; label: string }[]` (German labels, in display order) |
| `GET /api/admin/roles` | → `Role[]` |
| `POST /api/admin/roles` | `{ key, name, permissions: string[] }` → `Role` |
| `PATCH /api/admin/roles/:id` | `{ name?, permissions? }` → `Role` (`admin` cannot be changed → `409`) |
| `DELETE /api/admin/roles/:id` | → `204` (built-in roles → `409`) |

### Channels – read: `admin.access`, connect/disconnect: `channel.manage`, platform app credentials: global admin role

```ts
type Channel = ChannelRef & {
  external_id: string; connected_by: UserRef | null; connected_at: string;
  token_expires_at: string | null; scopes: string[];
  status: 'connected' | 'expiring' | 'expired';   // expiring = < 7 days left without a refresh token
};

// OAuth app of a platform. Client id and secret are write-only: no endpoint ever returns them.
type PlatformApp = {
  platform: Platform; configured: boolean; redirect_uri: string;
  has_config_id: boolean;                                   // a login configuration id is stored (Instagram only)
  updated_at: string | null; updated_by: UserRef | null;   // null while not configured
};
```

| Method & path | Body → Response |
|---|---|
| `GET /api/admin/platforms` | → `PlatformApp[]` (one per platform; configured = credentials stored) |
| `PUT /api/admin/platforms/:platform` | `{ client_id: string; client_secret: string; config_id?: string }` (trimmed, non-empty, ≤ 512 chars; for TikTok the client key, for Instagram the Meta app id/secret) → `204` – stores or replaces all values, encrypted with `TOKEN_ENC_KEY`; audit `platform_app.save` (without the values). `config_id` is the Facebook Login for Business configuration id: **required for Instagram** (`400 validation` if missing/empty), **rejected for YouTube/TikTok** (`400 validation` if non-empty; empty/`null` is ignored). Write-only like the other values |
| `DELETE /api/admin/platforms/:platform` | → `204` (`404` if none stored) – connected channels stay, but connecting new ones (and refreshing YouTube/TikTok tokens) fails with `409 conflict` until new credentials are stored; audit `platform_app.delete` |
| `GET /api/admin/channels` | → `Channel[]` |
| `POST /api/admin/oauth/:platform/start` | → `{ url: string }` – open it in the browser; `409 conflict` if no credentials (for Instagram: no configuration id) are stored for the platform. Instagram uses the Facebook Login for Business dialog (`https://www.facebook.com/dialog/oauth?client_id=…&config_id=…&redirect_uri=…&response_type=code&override_default_response_type=true&state=…`) |
| `GET /oauth/:platform/callback` | platform redirect target; finally redirects to `/channels?connected=<platform>&name=<names>` or `/channels?error=<message>`. Instagram: the token is a business integration system user token that covers every Instagram account the business shared; one channel is created (or reconnected) per account (`external_id` = Instagram professional account id, `display_name` = `@username`), `name` lists them comma-separated. These tokens do not expire (`token_expires_at: null`) and are never refreshed |
| `DELETE /api/admin/channels/:id` | → `204` |

### Notifications (Discord & Slack) – `integration.manage`

```ts
type WebhookEvent = 'post_published' | 'post_failed' | 'review_requested' | 'proposal_created' | 'reminder' | 'manual_task' | 'abtest_finished';
type Webhook = {
  id: string; name: string; kind: 'discord' | 'slack';
  url_hint: string;                 // e.g. "discord.com/…" – the URL itself is write-only and stored encrypted
  events: WebhookEvent[]; active: boolean; created_at: string; updated_at: string;
  last_status: 'queued' | 'sent' | 'failed' | null; last_error: string | null; last_at: string | null;
};
type Delivery = {
  id: string; event: WebhookEvent; status: 'queued' | 'sent' | 'failed'; attempts: number;
  last_error: string | null; created_at: string; sent_at: string | null; next_attempt_at: string;
};
```

| Method & path | Body → Response |
|---|---|
| `GET /api/admin/webhooks` | → `Webhook[]` |
| `GET /api/admin/webhooks/events` | → `{ key: WebhookEvent; label: string }[]` (German labels) |
| `POST /api/admin/webhooks` | `{ name, kind, url, events?, active? }` → `201 Webhook`. `url` must be `https://discord.com/api/webhooks/…` (also `discordapp.com`, `ptb.`/`canary.discord.com`) or `https://hooks.slack.com/services\|workflows\|triggers/…`, else `400`. `events` defaults to all |
| `PATCH /api/admin/webhooks/:id` | any of `{ name, kind, url, events, active }` → `Webhook`; changing `kind` needs a new `url` |
| `DELETE /api/admin/webhooks/:id` | → `204` (its delivery log goes too) |
| `POST /api/admin/webhooks/:id/test` | → `{ ok: true }` – sends a test message right away; `502 platform` with a German reason if the service refuses or is unreachable |
| `GET /api/admin/webhooks/:id/deliveries` | → `Delivery[]` (newest 50) |

Delivery: events are queued in `notification_log` (one row per subscribed active webhook) and sent by the `notify`
job – 10 s timeout, no redirects, up to 5 attempts with backoff 1, 2, 4, 8 min for timeouts, connection errors,
`429` and `5xx`; other `4xx` fail at once. Errors and logs never contain the URL. Discord messages are embeds with
`allowed_mentions: { parse: [] }` (no pings). Events are raised when a target is published (`post_published`) or
finally fails (`post_failed`), when a post is submitted for review (`review_requested`), for calendar reminders
(`reminder`), by the agent approval gate (`proposal_created`, via `fanout_hub::notify::proposal_created`), when a
YouTube community post is due and has to be posted by hand (`manual_task`, with the deep link) and when a
title/thumbnail test ends (`abtest_finished`, with the winner).
Sent/failed rows are deleted after 30 days.

### System – `audit.view`

```ts
type Job = {
  id: string; kind: 'publish' | 'metrics_sync' | 'media_cleanup' | 'notify' | 'calendar_reminders' | 'first_comment' | 'comment_sync' | 'trend_sync' | 'ab_test';
  status: 'queued' | 'running' | 'done' | 'failed';
  run_at: string; attempts: number; last_error: string | null; updated_at: string;
  post: { id: string; title: string } | null; channel: ChannelRef | null;
};
type AuditEntry = {
  id: number; at: string; actor: UserRef | null; action: string; target: string | null; detail: unknown;
  actor_kind: 'session' | 'human' | 'agent' | null;   // login session, personal token, agent token / MCP; null = system
  token_id: string | null;                           // the API token used
};
```

| Method & path | Body → Response |
|---|---|
| `GET /api/admin/system` | → `{ version: string; db_bytes: number; media_bytes: number; asset_bytes: number; jobs: { queued: number; running: number; failed_24h: number } }` |
| `GET /api/admin/jobs?status=` | → `Job[]` (newest first, max 200) |
| `POST /api/admin/jobs/:id/retry` | → `Job` (failed jobs only; publish jobs also need `post.publish` on their channel) |
| `GET /api/admin/audit?before_id=&limit=` | → `AuditEntry[]` (newest first, default 100) |

## Studio

### Channels – `channel.view`

| Method & path | Response |
|---|---|
| `GET /api/channels` | → `(ChannelRef & { status: 'connected' \| 'expiring' \| 'expired' })[]` – only channels the user has any permission on |
| `GET /api/channels/:id/tiktok/creator-info` | → `{ creator_username: string; privacy_level_options: string[]; comment_disabled: boolean; duet_disabled: boolean; stitch_disabled: boolean; max_video_post_duration_sec: number }` (live from TikTok) |
| `GET /api/channels/:id/youtube/playlists` | → `{ id: string; title: string }[]` (live from YouTube) |

### Media – `post.create`

| Method & path | Body → Response |
|---|---|
| `POST /api/media?filename=&duration_ms=&width=&height=` | **raw file bytes** as body, `Content-Type` = file type → `Media`. Allowed: video (`video/mp4`, `quicktime`, `webm`, `x-m4v`), image (`image/jpeg`, `png`, `webp`, `gif`) or subtitle by extension (`.vtt` → `text/vtt`, `.srt` → `application/x-subrip`, type forced); else `400`. Optional total cap `MEDIA_QUOTA_BYTES` (`409` when full). Max size `MAX_UPLOAD_BYTES` (default 4 GiB). For images the Hub reads `width`/`height` from the file header itself (the query values are only a fallback); they drive the aspect-ratio checks. |
| `GET /api/media/:id/content` | → file bytes (`post.view`; only own uploads or media of a post the caller can view, else `404`). Served with `Content-Security-Policy: sandbox; default-src 'none'`; everything except video/image as `attachment`. |
| `GET /api/media/:id/stream` | Same file, permission check and headers as `/content`, for players (`<video>`, `<img>`; works with the session cookie). Supports a single HTTP range (`Range: bytes=0-1`, `bytes=500-`, `bytes=-500`) → `206` with `Content-Range`; always `Accept-Ranges: bytes`; several ranges or an unknown unit → the whole file (`200`); a start beyond the end → `416` with `Content-Range: bytes */<size>`. `Cache-Control: private, max-age=300`. Safari/iOS only plays video from servers that answer range requests. |

Cleanup (daily job `media_cleanup`): a media file is deleted from storage once it is older than 2 days and nothing
needs it. A post needs its files while it is not finished and for `MEDIA_RETENTION_DAYS` (default 30) after its
last change once it is `published`/`partially_failed`/`failed`. Counted as a reference: the post's video, every
target's own video, gallery items, any `media_id` inside the cover or the target options (captions, thumbnails …),
`{ "kind": "media", "id": … }` sources anywhere in the post's `project`, thumbnails of planned/running A/B tests
(and for 2 days after they finish) and the images of open manual tasks.

### Upload sessions (chunked, resumable)

`POST /api/media` and `POST /api/assets` carry the whole file in one request. Behind a reverse proxy that is fragile:
Traefik v3 (Coolify) cuts requests whose body takes longer than 60 s (`respondingTimeouts.readTimeout`, answered with
`504`), Cloudflare-style proxies refuse bodies over 100 MB. Upload sessions split the file into parts, each its own
short request backed by one S3 multipart upload; a failed part is sent again on its own. Studio and CLI use them
whenever the Hub offers them (they fall back to the single request on `404`/`405` from `POST /api/uploads`).

Permission: `post.create` for `kind: "media"`, `asset.upload` for `kind: "asset"`. A session belongs to its creator;
everybody else gets `404`. Agent tokens may use every session endpoint (like the single-request uploads).

```ts
type UploadSession = {
  id: string; kind: 'media' | 'asset'; filename: string; content_type: string;
  size: number;                     // total bytes
  part_size: number;                // every part except the last has exactly this size; the last one the rest
  part_count: number;
  parts: { number: number; size: number }[];   // parts that arrived (ascending)
  received_bytes: number;
  status: 'open' | 'completed';
  expires_at: string;               // 24 h after creation (fixed, parts do not extend it)
};
```

| Method & path | Body → Response |
|---|---|
| `POST /api/uploads` | `{ kind, filename, size, content_type?, part_size?, duration_ms?, width?, height?, folder_id?, tags?, license_note? }` → `201 UploadSession`. `part_size` 5–16 MiB (default 8 MiB, at most 10,000 parts). Same rules as the single request: allowed types for media (`400`), `size` ≤ `MAX_UPLOAD_BYTES` (`400`), quota (`409` when the file does not fit). The session reserves its full `size`: open sessions count against the quota (also for single-request uploads) until they are completed, aborted or expired. Per user at most 4 open sessions and 2 × `MAX_UPLOAD_BYTES` open bytes (`409`). `folder_id`, `tags` (normalized like `PATCH /api/assets/:id`) and `license_note` (≤ 500) only for assets; an unknown folder is `400`, never `404`. |
| `PUT /api/uploads/:id/parts/:n` | **raw part bytes** (`n` from 1) → `UploadSession`. The body must have exactly the part's size (`400` otherwise, at most 16 MiB are read). Parts may arrive in any order and in parallel; sending a part again replaces it. `409` once completed. |
| `GET /api/uploads/:id` | → `UploadSession` – after a failure, send only the parts missing in `parts`. |
| `POST /api/uploads/:id/complete` | → `201 Media` / `201 Asset`, exactly as from the single-request endpoint (images get their dimensions from the file). All parts must be there (`400` names the missing ones); the quota is checked again (`409`, the session stays open). Calling it again after success → `200` with the same object, so a client may simply retry. |
| `DELETE /api/uploads/:id` | → `204`; discards the parts. |

Expired open sessions (24 h after creation) are aborted by the daily `media_cleanup` job; completed ones are forgotten a
day after completion. The Hub holds at most one part per request in memory.

Client recipe (Studio and CLI): 8 MiB parts, sequentially; each part request has its own timeout (120 s) and up to 5
attempts on network errors, `5xx`, `408` and `429` with exponential backoff (1 s, 2 s, 4 s …); before a retry
`GET /api/uploads/:id` shows whether the part arrived after all. Cancel → `DELETE`.

### Posts

```ts
type PostStatus = 'draft' | 'in_review' | 'approved' | 'scheduled' | 'publishing' | 'published' | 'partially_failed' | 'failed';
type TargetStatus = 'pending' | 'scheduled' | 'uploading' | 'processing' | 'manual' | 'published' | 'failed';
// manual: waits for a person to post it by hand (YouTube community post, see "Manual tasks")
type PostKind = 'video' | 'gallery' | 'youtube_community';
// video: one video (media). gallery: ordered images and/or videos (media_items) → Instagram image post /
// image story / carousel, TikTok photo post. youtube_community: text + optional images (media_items) or a poll,
// never published automatically (see "Manual tasks").

type YouTubeOptions = {
  description?: string;            // overrides the post description for this platform
  title?: string;                  // defaults to post.title
  privacy: 'private' | 'unlisted' | 'public';   // visibility once released
  category_id: string;             // e.g. "22"
  playlist_id?: string | null;
  tags: string[];
  language?: string | null;        // e.g. "de"
  made_for_kids: boolean;
  notify_subscribers: boolean;
  embeddable: boolean;
  public_stats_viewable: boolean;
  license: 'youtube' | 'creativeCommon';
  paid_product_placement: boolean;
  contains_synthetic_media: boolean;
  captions: { media_id: string; language: string; name: string }[];   // .vtt/.srt media ≤ 1 MB
  first_comment?: string | null;   // posted as the channel right after publishing (≤ 10,000 chars, 50 quota units)
  poll_options: string[];          // youtube_community only: 2–5 answers, 1–65 chars each; not together with images
};
type TikTokOptions = {
  description?: string;
  privacy_level: string;           // one of creator-info privacy_level_options
  disable_comment: boolean; disable_duet: boolean; disable_stitch: boolean;
  brand_content_toggle: boolean; brand_organic_toggle: boolean; is_aigc: boolean;
  // gallery (photo post) only:
  title?: string | null;           // ≤ 90 chars, default post.title
  auto_add_music: boolean;         // default true
  photo_cover_index: number;       // 0-based index of the cover photo, default 0
  // first_comment is refused (400): TikTok has no comment API
};
type InstagramOptions = {
  description?: string;
  media_type: 'REELS' | 'STORIES' | 'FEED';   // video: REELS/STORIES; gallery: FEED (image post / carousel) or STORIES (one image)
  share_to_feed: boolean;
  location_id?: string | null;
  collaborators: string[];         // usernames, max 3
  user_tags: string[];             // usernames
  audio_name?: string | null;
  trial_reel: boolean;             // show to non-followers first
  trial_graduation: 'MANUAL' | 'SS_PERFORMANCE';   // default MANUAL; only used with trial_reel
  is_ai_generated: boolean;        // default false
  first_comment?: string | null;   // ≤ 2,200 chars; needs instagram_manage_comments (see "Plattform-Setup")
};

type Target = {
  id: string; channel: ChannelRef;
  options: YouTubeOptions | TikTokOptions | InstagramOptions;
  scheduled_at: string | null;     // per-channel override; effective time = target.scheduled_at ?? post.scheduled_at
  status: TargetStatus; remote_id: string | null; remote_url: string | null;
  error: string | null; published_at: string | null;
  // Result of the automatic first comment; null when none was asked for.
  first_comment: { status: 'pending' | 'done' | 'failed'; comment_id?: string; error?: string; at?: string } | null;
  // Own video of this target (e.g. the Studio's render in this platform's format); null = the post's video.
  media_id: string | null;
  // The file this target publishes: its own video, else post.media (always present on targets of this Hub,
  // clients detect per-target media by this field).
  media: Media | null;
};
type MediaItem = Media & { alt_text: string };   // alt_text ≤ 1,000 chars (Instagram images)
type Post = {
  id: string; title: string; description: string; campaign: string | null;
  status: PostStatus;
  kind: PostKind;
  media: Media | null;             // the video of a `video` post
  media_items: MediaItem[];        // `gallery` / `youtube_community` entries in order (max 35)
  cover: { kind: 'frame'; time_ms: number } | { kind: 'image'; media_id: string } | null;   // image: JPEG/PNG/WebP ≤ 2 MB
  scheduled_at: string | null;
  created_by: UserRef; approved_by: UserRef | null;
  created_at: string; updated_at: string;
  targets: Target[];
  series_id: string | null; episode: number | null;
  comment_count: number;           // all comments incl. replies
  open_comment_count: number;      // unresolved top-level comments
  has_project: boolean;
  project?: Project | null;        // only in single-post responses (GET/POST/PATCH /api/posts/:id), not in lists
};
// Edit decision list, shape in docs/roadmap/ARCHITECTURE.md. The Hub stores it as opaque JSON: it must be an
// object with an integer `version` ≤ 1 and at most 512 KB serialized (else 400).
type Project = { version: number; [key: string]: unknown };
type PostInput = {                 // POST body; PATCH takes any subset
  title: string; description: string; campaign?: string | null;
  kind?: PostKind;                 // default 'video'
  media_items?: { media_id: string; alt_text?: string }[];   // replaces all entries
  media_id?: string | null;
  cover?: Post['cover'];
  scheduled_at?: string | null;
  project?: Project | null;        // null clears
  series_id?: string | null;       // must exist (400)
  episode?: number | null;         // 1 … 100000
  targets: {
    channel_id: string; options: Target['options']; scheduled_at?: string | null;
    // Own video for this target (video posts). Absent = the target keeps its current own video, unless the same
    // request changes the post's media_id; null = use the post's video.
    media_id?: string | null;
  }[];
};
```

Per-target media: a `video` post has one post-level video (`media_id`) as the default, and each target may name
its own video (`targets[].media_id`), for example a 16:9 file for YouTube and a 9:16 file for TikTok. The scheduler
publishes `target.media_id ?? post.media_id`. A target's own video is checked like the post's video (must be a video,
the caller's own upload or already used by a post they can view, else `403`) when it is set and again on schedule.
It is downloadable (`GET /api/media/:id/content`) for whoever may view that target's channel. Changing the post's
`media_id` to a different file clears every target's own video (they are renders of the old one) unless the same
request sets `targets[].media_id` again. Own videos are ignored for `gallery` and `youtube_community` posts.

Re-approval: an approved post that is edited in any way – including a new post video or new per-target videos –
goes back to `draft` and loses `approved_by`, so a changed video always needs a new approval (or a caller with
`post.approve`, who may schedule drafts directly). `scheduled`/`publishing` posts cannot be edited (`409`): to swap
their video, unschedule first (back to `approved`), then edit (→ `draft`).

| Method & path | Permission | Body → Response |
|---|---|---|
| `GET /api/posts?status=&campaign=&from=&to=&q=` | `post.view` | → `Post[]`; `from`/`to` filter on the effective schedule or publish time |
| `GET /api/posts/campaigns` | `post.view` | → `{ name: string; count: number }[]` |
| `GET /api/posts/:id` | `post.view` | → `Post` |
| `POST /api/posts` | `post.create` (on every target channel) | `PostInput` → `Post` (status `draft`) |
| `PATCH /api/posts/:id` | `post.edit.own` (own) / `post.edit.any` | partial `PostInput` → `Post`. Only while `draft`, `in_review` or `approved`; editing an approved post sets it back to `draft`. Replacing `targets` replaces all of them. |
| `DELETE /api/posts/:id` | `post.delete` | → `204` (not while `publishing`) |
| `POST /api/posts/:id/submit` | `post.submit` | → `Post` (`draft` → `in_review`) |
| `POST /api/posts/:id/approve` | `post.approve` | → `Post` (`draft`/`in_review` → `approved`) |
| `POST /api/posts/:id/reject` | `post.approve` | `{ reason? }` → `Post` (`in_review` → `draft`) |
| `POST /api/posts/:id/schedule` | `post.publish` on every target channel | `{ scheduled_at?: string \| null }` (null/absent = now) → `Post` (`scheduled`). Needs status `approved`, or the caller also holds `post.approve`. Requires media (a `video` post: a video for every target, its own or the post's). Referenced media (video, targets' own videos, cover, captions) must be the caller's own upload or already used by a post they can view (`403`). |
| `POST /api/posts/:id/unschedule` | `post.publish` | → `Post` (post must be `scheduled`/`publishing`, else `409`; only targets with status `scheduled` go back to `pending` – YouTube videos already uploaded for a later release are deleted on YouTube; back to `approved` once all targets are pending) |
| `POST /api/posts/:id/targets/:target_id/visibility` | `post.visibility` | `{ privacy: 'private' \| 'unlisted' \| 'public' }` → `Target` (YouTube only, published targets) |
| `POST /api/posts/:id/targets/:target_id/retry` | `post.publish` | → `Target` (failed targets only) |

Publishing: YouTube targets upload immediately as `private` with `publishAt` (YouTube releases them); TikTok and
Instagram targets are published by the Hub's scheduler at the effective time. With `first_comment` set, the comment
is posted right after the target is live (job `first_comment`, retried up to 4 times; the result is in
`target.first_comment`).

Checks when scheduling (`400`, German message prefixed with the platform):

| Kind | Platform | Rules |
|---|---|---|
| `video` | all | as before (YouTube title ≤ 100, description ≤ 5,000, no `<`/`>`; captions ≤ 2,200; Reels ≤ 15 min …) |
| `gallery` | Instagram | 1 image → image post (`FEED`) or image story (`STORIES`); 2–20 entries → carousel (images and/or videos, cropped to the first item). Images **JPEG only**, ≤ 8 MB, feed images 4:5 … 1.91:1. A single video is refused (post it as `video`). Caption ≤ 2,200 chars, ≤ 30 hashtags, ≤ 20 @mentions, ≤ 3 collaborators |
| `gallery` | TikTok | photo post: 1–35 photos, **JPEG or WebP**, ≤ 20 MB, ≤ 1080p (short side ≤ 1080, long side ≤ 1920), no videos; title ≤ 90, description ≤ 4,000 |
| `gallery` | YouTube | refused – use `youtube_community` |
| `youtube_community` | YouTube only | text or images; ≤ 10 images (≤ 16 MB each) **or** a poll with 2–5 answers |

Instagram: image and carousel containers are created from signed `PUBLIC_BASE_URL/public/media/…` URLs; a carousel
first creates one item container per entry, waits until all are `FINISHED`, then the `CAROUSEL` container, then
`media_publish` (status polled once a minute, max. 2 h). TikTok photo posts use `POST /v2/post/publish/content/init/`
with `media_type: PHOTO`, `post_mode: DIRECT_POST` and `source: PULL_FROM_URL` (the same signed URLs – the domain or
URL prefix must be verified at TikTok, see "Plattform-Setup").

| Method & path | Permission | Body → Response |
|---|---|---|
| `POST /api/posts/:id/targets/:target_id/thumbnail` | `post.publish` | `{ media_id }` (JPEG/PNG ≤ 50 MB) → `204`. Sets a custom thumbnail on a YouTube video that is already uploaded (`thumbnails.set`, 50 units). `409` while an A/B test runs on the video |

### Manual tasks (YouTube community posts)

YouTube has no generally available API for community posts: `posts.insert` exists only as a pilot for selected
partners (public access planned for 2027), and it cannot schedule. A `youtube_community` post therefore never
publishes by itself. At its planned time the scheduler creates a task with the prepared content and a deep link to
the channel's posts tab and sets the target to `manual` (post status `publishing`). Someone posts it on YouTube
and marks the task done.

```ts
type ManualTask = {
  id: string; kind: 'youtube_community'; post_id: string; target_id: string; channel: ChannelRef;
  title: string;                   // "Jetzt in YouTube Studio posten"
  payload: { post_title: string; text: string; image_media_ids: string[]; poll_options: string[] };
  images: Media[];                 // the images, downloadable via /api/media/:id/content
  deep_link: string;               // https://www.youtube.com/channel/<channel id>/posts
  status: 'open' | 'done' | 'dismissed';
  due_at: string; created_at: string; done_at: string | null;
};
```

| Method & path | Permission | Body → Response |
|---|---|---|
| `GET /api/manual-tasks?status=open\|done\|dismissed\|all` | `post.view` (per channel) | → `ManualTask[]` (default `open`, newest first) |
| `POST /api/manual-tasks/:id/done` | `post.publish` | `{ remote_url?: string }` (https link to the post) → `ManualTask`; the target becomes `published`. `409` if not open |
| `POST /api/manual-tasks/:id/dismiss` | `post.publish` | → `ManualTask`; the target becomes `failed` ("Der Community-Post wurde nicht gepostet") |

Unscheduling the post removes open tasks and sets `manual` targets back to `pending`.

### Comment inbox – `comment.view` (read), `comment.moderate` (everything else), per channel

The job `comment_sync` reads new top-level comments every hour: YouTube via `commentThreads.list`
(`allThreadsRelatedToChannelId`, newest first, at most 3 pages of 100 = 3 quota units per channel and run, stops
at already known comments), Instagram via `GET /{media-id}/comments` for the 25 newest published posts of the last
60 days (needs `instagram_manage_comments`; channels without it are skipped). **TikTok** offers no API to read or
answer comments on one's own videos (only the Research API for academic use) – TikTok is not in the inbox. Stored
per comment: author name, text, counters, timestamps and the inbox state; comments by the channel itself are left
out. Comments are deleted after 180 days (done ones after 90).

```ts
type Comment = {
  id: string; channel: ChannelRef; remote_id: string; remote_media_id: string;
  post_id: string | null; target_id: string | null; post_title: string | null;   // when the video/media came from Fanout
  author_name: string; text: string; like_count: number; reply_count: number; published_at: string;
  answered: boolean;               // the channel replied (seen in the sync or replied via Fanout)
  hidden: boolean; done_at: string | null;
  sentiment: 'positive' | 'neutral' | 'negative' | 'question' | null;
  url: string | null;              // YouTube: link to the comment; Instagram: link to the post
};
```

| Method & path | Body → Response |
|---|---|
| `GET /api/comments?status=open\|done\|all&unanswered=true&channel_id=&post_id=&sentiment=<label>\|none&q=&before=&limit=` | → `Comment[]` (newest first; default `status=open` = not done, `limit` 100, max 500; `before` = `published_at` cursor) |
| `POST /api/comments/:id/reply` | `{ text }` (≤ 2,200) → `Comment` – replies as the channel (YouTube `comments.insert`, 50 units; Instagram `POST /{comment-id}/replies`); marks it answered and done |
| `POST /api/comments/:id/hide` | `{ hidden?: boolean }` (default true) → `Comment` – YouTube `comments.setModerationStatus` `rejected`/`published` (50 units), Instagram `hide=true/false` |
| `DELETE /api/comments/:id` | → `204` – Instagram only. YouTube only lets a channel delete its **own** comments, so other people's comments can only be hidden (`409`) |
| `POST /api/comments/:id/done` | `{ done?: boolean }` (default true) → `Comment` |
| `POST /api/comments/sentiment` | `{ labels: { id: string; sentiment: Sentiment \| null }[] }` (≤ 500) → `{ updated: number }` – bulk labels computed by the Studio's **local** AI (no cloud AI); comments the caller may not moderate are skipped |
| `POST /api/comments/sync` | `{ channel_id?: string }` → `202` – queues an immediate sync (one job per channel). At most once per channel and 15 minutes (`409` for a single requested channel; throttled channels are skipped otherwise) |

Read budgets (rolling, recorded in `quota_log`, so they hold across runs, restarts and manual syncs): YouTube at most
100 list pages (= units) per channel and 24 h, Instagram at most 60 comment reads per account and hour. When a
budget is used up the sync stops for that channel and continues in a later run.

Instagram calls without the permission answer `502 platform` with "Dem Kanal fehlt die Berechtigung
„instagram_manage_comments“ …".

### Title & thumbnail A/B tests – `abtest.manage` (create/cancel), `analytics.view` (read)

YouTube's own "Test & Compare" (YouTube Studio) has no API. Fanout rotates the variants itself on a **published**
YouTube video: variant 1 goes live at `start_at`, every `rotation_minutes` the next one (round robin), each switch
via `videos.update` (title; the full snippet is sent back) and/or `thumbnails.set`, recording the public view
counter at each switch. At `ends_at` the variant with the most **views per hour** across its windows wins and stays
live. It only counts as `clear_winner` with a lead of ≥ 5 % over the second; otherwise variant 1 is restored.

Limits – please show them in the UI: the public view counter lags and is rounded for fresh videos; windows fall on
different times of day and on an ageing video (round robin only evens this out over many rotations); views per
hour ignore click-through rate and watch time, which YouTube's own test weighs. Each switch costs about 101 quota
units (`videos.list` + `videos.update` + `thumbnails.set`) – a 7-day test with 3-hour rotation ≈ 5,700 units.
All tests of the Hub share a rolling budget of 3,000 units per 24 h: creating a test is refused (`409`) when the
planned/running tests together would need more per day at their rotation (60-min rotation ≈ 2,424 units/day), and
a due switch without budget waits an hour (the current variant stays live longer). Starting and ending are budgeted
the same way, except that the winner is always applied at the end.

```ts
type AbTest = {
  id: string; target_id: string; post_id: string; channel_id: string; video_id: string;
  status: 'planned' | 'running' | 'finished' | 'cancelled' | 'failed';
  rotation_minutes: number; duration_hours: number; start_at: string; ends_at: string;
  current_variant: number | null; winner_variant: number | null; clear_winner: boolean | null;
  error: string | null; created_at: string; finished_at: string | null;
  variants: { position: number; title: string | null; thumbnail_media_id: string | null;
              windows: number; hours: number; views: number; views_per_hour: number | null }[];
};
```

| Method & path | Body → Response |
|---|---|
| `GET /api/ab-tests?target_id=&post_id=` | → `AbTest[]` |
| `GET /api/ab-tests/:id` | → `AbTest` |
| `POST /api/ab-tests` | `{ target_id, variants: { title?: string; thumbnail_media_id?: string }[], rotation_minutes?: number, duration_hours?: number, start_at?: string }` → `201 AbTest`. 2–3 variants, all with a title (≤ 100, no `<`/`>`) and/or all with a thumbnail (JPEG/PNG ≤ 50 MB, own upload); `rotation_minutes` 60–10,080 (default 180), `duration_hours` 2–720 (default 168) and long enough for two windows per variant; one test per video at a time (`409`) |
| `POST /api/ab-tests/:id/cancel` | → `AbTest` (`cancelled`; a running test switches back to variant 1) |

### Trend radar – `trend.view` (read), `trend.manage` (watchlists, sync)

The job `trend_sync` runs every 6 h with the token of a connected YouTube channel: the "most popular" chart
(`videos.list chart=mostPopular`, 1 unit) for every region/category of the watchlists plus `DE` (max. 5), and once
a day per watchlist a search for each keyword (`search.list` order=viewCount, last 7 days, 100 units + 1 for the
numbers). At most 10 keywords are searched per rolling 24 h for the whole Hub (≈ 1,010 units, recorded in
`quota_log`, so the budget holds across runs, manual syncs and restarts); a watchlist is searched completely or waits
for budget, and editing its keywords does not make it due again the same day. Each run stores the sampled videos and their
terms (tags and #hashtags) weighted by views per hour since publishing. A term is **rising** when its weight in the
latest run is ≥ 1.2 × its average of the 7 days before, when it is new since then, or – without history yet – when
several videos use it. Data is kept 30 (videos) / 60 days (terms).

```ts
type Watchlist = { id: string; name: string; keywords: string[]; region_code: string; category_id: string | null;
                   created_at: string; last_search_at: string | null };
type Trends = {
  scopes: { scope: string; kind: 'chart' | 'search'; region: string | null; category_id: string | null;
            watchlist_id: string | null; keyword: string | null; last_run_at: string }[];
  rising: { term: string; scope: string; videos: number; velocity: number; previous_velocity: number | null;
            growth: number | null; is_new: boolean }[];                         // top 50
  top_videos: { scope: string; video_id: string; title: string; channel_title: string; tags: string[];
                views: number; published_at: string | null; rank: number; views_per_hour: number; url: string }[];
  own_hashtags: { tag: string; posts: number; views_last_7d: number; views_previous_7d: number;
                  growth: number | null }[];   // from the own published posts (channels with analytics.view)
};
```

| Method & path | Body → Response |
|---|---|
| `GET /api/trends?scope=&watchlist_id=` | → `Trends` (`scope` e.g. `chart:DE:0` or `search:<watchlist id>:<keyword>`; default: all) |
| `POST /api/trends/sync` | → `202` – moves the next `trend_sync` run to now; at most once per hour for the whole Hub (`409` otherwise). Searches stay within the daily budget |
| `GET /api/trends/watchlists` | → `Watchlist[]` |
| `POST /api/trends/watchlists` | `{ name, keywords?: string[] (≤ 10, ≤ 80 chars), region_code?: string (ISO 3166-1 alpha-2, default DE), category_id?: string \| null }` → `201 Watchlist` |
| `PATCH /api/trends/watchlists/:id` | partial body → `Watchlist` (new keywords are searched at the next daily search of the list) |
| `DELETE /api/trends/watchlists/:id` | → `204` (its trend data goes too) |

### Ideas – read `post.view`, create `post.create`, edit/delete: own ideas or `post.edit.any`

```ts
type Idea = { id: string; title: string; note: string; source_link: string | null; created_by: UserRef | null;
              created_at: string; updated_at: string };
```

`GET /api/ideas?q=` → `Idea[]`, `POST /api/ideas` `{ title, note?, source_link? }` (http(s) link, e.g. a trend video)
→ `201 Idea`, `PATCH /api/ideas/:id` `{ title?, note?, source_link? }`, `DELETE /api/ideas/:id` → `204`.
"Save a trend as an idea" is a `POST /api/ideas` with the trend's term as title and its video URL as `source_link`.

### Comments – anyone who can view the post

Review feedback, optionally pinned to a video position. Replies are one level deep (answering a reply attaches
to its thread).

```ts
type Comment = {
  id: string; post_id: string; parent_id: string | null; author: UserRef | null; body: string;
  timecode_ms: number | null;      // 0 … 86 400 000
  resolved: boolean; resolved_at: string | null; resolved_by: UserRef | null;
  created_at: string; edited_at: string | null;
  replies?: Comment[];             // top-level comments only
};
```

| Method & path | Permission | Body → Response |
|---|---|---|
| `GET /api/posts/:id/comments` | view the post | → `Comment[]` threads, by `timecode_ms` (none last), then time; replies by time |
| `POST /api/posts/:id/comments` | view the post | `{ body, timecode_ms?, parent_id? }` (body ≤ 5000 chars) → `201 Comment` |
| `PATCH /api/posts/:id/comments/:comment_id` | author | `{ body?, timecode_ms? }` (`null` removes the timecode) → `Comment` |
| `DELETE /api/posts/:id/comments/:comment_id` | author, or `post.edit.any` on the post's channels | → `204`; deleting a thread removes its replies |
| `POST /api/posts/:id/comments/:comment_id/resolve` | edit rights on the post (`post.edit.own` as creator / `post.edit.any`) | `{ resolved?: boolean }` (default `true`; `false` reopens) → `Comment` |

### Series – read `post.view`, write `planning.manage` (on every channel of the series)

Times are **Europe/Berlin local time** (summer time handled).

```ts
type Cadence =
  | { kind: 'weekly'; weekdays: number[]; time: string; every_weeks?: number; start?: string }  // weekdays 1 = Mon … 7 = Sun; time "HH:MM"; every_weeks 1…52 (> 1 needs start)
  | { kind: 'interval'; every_days: number; start: string; time: string };                     // every_days 1…365
type Series = {
  id: string; name: string; description: string; channels: ChannelRef[]; cadence: Cadence;
  template_id: string | null; checklist: { label: string }[]; color: string | null;   // "#rrggbb"
  active: boolean; post_count: number; created_at: string; updated_at: string;
};
type SlotPost = { id: string; title: string; status: PostStatus; episode: number | null; at: string | null };
```

| Method & path | Body → Response |
|---|---|
| `GET /api/series?active=` | → `Series[]` (series with channels only if the caller sees one of them) |
| `GET /api/series/:id` | → `Series` |
| `POST /api/series` | `{ name, description?, channel_ids?, cadence, template_id?, checklist?, color?, active? }` → `201 Series`; `checklist` also accepts plain strings (≤ 50 items, ≤ 200 chars) |
| `PATCH /api/series/:id` | any subset → `Series` |
| `DELETE /api/series/:id` | → `204`; posts stay and lose their `series_id` |
| `GET /api/series/:id/slots?from=&to=` | dates, default today ± 28 days, ≤ 400 days → `{ series_id, from, to, slots: { at: string; date: string; status: 'filled' \| 'missing' \| 'open'; post: SlotPost \| null }[]; unassigned: SlotPost[] }`. A post's time is its first publish time, else its schedule; each post fills the nearest free slot within half the distance to the neighbouring slots (max. 3 days). `missing` = past slot without post, `open` = future slot without post; `unassigned` = series posts in the range (or without date) that fill no slot |

Posts join a series through `series_id` / `episode` in `PostInput`; the caller needs edit rights on the post and
must be able to see the series (else `400`). `post_count` and the posts in `slots`/`unassigned` only include
posts the caller can view (global `post.view`, or `post.view` on one of the post's channels).

### Calendar – read `post.view`, write `planning.manage` (on the channel when one is set)

```ts
type CalendarEvent = {
  id: string; title: string; description: string; kind: 'holiday' | 'event' | 'campaign' | 'reminder';
  starts_on: string; ends_on: string | null;      // dates, inclusive, ≤ 366 days
  channel: ChannelRef | null; series_id: string | null;
  reminder_days_before: number | null;            // 0 … 365; a `reminder` notification goes out that many days before
  created_by: UserRef | null; created_at: string; updated_at: string;
};
type Holiday = {
  date: string; name: string;                     // German name
  nationwide: boolean; states: string[];          // state codes (BW, BY, BE, BB, HB, HH, HE, MV, NI, NW, RP, SL, SN, ST, SH, TH)
  note: string | null;                            // e.g. only in parts of a state
};
```

| Method & path | Body → Response |
|---|---|
| `GET /api/calendar?from=&to=&holidays=&channel_id=` | → `{ from, to, events: CalendarEvent[]; holidays: Holiday[] }` (default: first of this month + 41 days, ≤ 400 days; `holidays=false` leaves them out; `channel_id` keeps events of that channel and those without channel) |
| `GET /api/calendar/holidays?year=` or `?from=&to=` | any signed-in user → `Holiday[]` |
| `POST /api/calendar/events` | `{ title, description?, kind?, starts_on, ends_on?, channel_id?, series_id?, reminder_days_before? }` (`kind` default `event`) → `201 CalendarEvent` |
| `PATCH /api/calendar/events/:id` | any subset → `CalendarEvent`; changing the date or lead time re-arms the reminder |
| `DELETE /api/calendar/events/:id` | → `204` |

Public holidays are computed (Easter-based ones included), never stored. Reminders: the hourly
`calendar_reminders` job sends one `reminder` notification per event once `starts_on − reminder_days_before` is
reached (Berlin date) and the event has not started yet.

### Templates – read `post.view`, write `post.create`

```ts
type Template = { id: string; kind: 'text' | 'hashtags'; name: string; body: string; updated_at: string };
```

`GET /api/templates` → `Template[]`, `POST /api/templates` `{ kind, name, body }`, `PATCH /api/templates/:id` `{ name?, body? }`, `DELETE /api/templates/:id`.

### Assets

```ts
type AssetKind = 'audio' | 'image' | 'video' | 'font' | 'other';
type AssetFolder = { id: string; parent_id: string | null; name: string; asset_count: number };
type Asset = {
  id: string; folder_id: string | null; name: string; kind: AssetKind; content_type: string; size: number;
  duration_ms: number | null; width: number | null; height: number | null;
  tags: string[]; license_note: string; uploaded_by: UserRef; created_at: string;
  used_in: { id: string; title: string }[];   // reserved, currently always []
};
```

| Method & path | Permission | Body → Response |
|---|---|---|
| `GET /api/assets/folders` | `asset.view` | → `AssetFolder[]` (flat; build the tree from `parent_id`) |
| `POST /api/assets/folders` | `asset.upload` | `{ name, parent_id? }` → `AssetFolder` |
| `PATCH /api/assets/folders/:id` | `asset.manage` | `{ name?, parent_id? }` → `AssetFolder` |
| `DELETE /api/assets/folders/:id` | `asset.manage` | → `204` (folder must be empty → else `409`) |
| `GET /api/assets?folder_id=&kind=&q=` | `asset.view` | → `Asset[]`; `folder_id=root` lists assets without folder, absent = all |
| `GET /api/assets/usage` | `asset.view` | → `{ bytes: number; quota_bytes: number \| null }` |
| `POST /api/assets?filename=&folder_id=&duration_ms=&width=&height=` | `asset.upload` | **raw file bytes** → `Asset` (`409` if the quota would be exceeded). Large files: [upload sessions](#upload-sessions-chunked-resumable) with `kind: "asset"` (also take `tags` and `license_note`) |
| `PATCH /api/assets/:id` | uploader or `asset.manage` | `{ name?, folder_id?, tags?, license_note? }` → `Asset` |
| `DELETE /api/assets/:id` | uploader or `asset.manage` | → `204` |
| `GET /api/assets/:id/content` | `asset.view` | → file bytes |

### Analytics – `analytics.view`

```ts
type Metrics = {
  views: number; likes: number; comments: number; shares: number; saves: number | null;
  reach: number | null; watch_time_minutes: number | null; avg_view_duration_s: number | null;
};
```

| Method & path | Response |
|---|---|
| `GET /api/analytics/overview?from=&to=&channel_id=` (repeatable `channel_id`) | `{ totals: Metrics; previous_totals: Metrics; by_platform: { platform: Platform; views: number; likes: number; comments: number; shares: number; followers: number \| null; follower_delta: number \| null }[]; daily: { date: string; youtube: number; tiktok: number; instagram: number }[]; top_posts: { post_id: string; title: string; platforms: Platform[]; views: number; avg_view_duration_s: number \| null }[]; last_sync_at: string \| null }` – daily = views gained per day (from snapshot deltas); previous_totals = same-length period before `from` |
| `GET /api/analytics/posts/:id` | `{ targets: { target_id: string; channel: ChannelRef; latest: Metrics \| null; series: ({ at: string } & Metrics)[] }[] }` |
| `GET /api/analytics/posts/:id/youtube` | `{ retention: { ratio: number; watch_ratio: number }[]; traffic_sources: { source: string; views: number }[] }` (live from the YouTube Analytics API) |
| `GET /api/analytics/export?from=&to=` | `analytics.export` → `text/csv` |
| `GET /api/analytics/targets/:id/retention` | YouTube targets only (`409` otherwise) → `{ target_id; video_id; duration_ms: number \| null; points: { ratio: number; at_ms: number \| null; audience_watch_ratio: number; relative_retention: number \| null }[]; biggest_drop_at: number \| null }` – live from the Analytics API (`dimensions=elapsedVideoTimeRatio`, metrics `audienceWatchRatio,relativeRetentionPerformance`; data lags 1–2 days). `at_ms` maps a point to the video so the Studio can show the frame where viewers drop off; `relative_retention` 0.5 = typical for videos of that length |
| `GET /api/analytics/posts/:id/compare` | → `{ target_id; channel: ChannelRef; status; published_at; remote_url; snapshot_at; views; views_24h; likes; comments; shares; saves; reach; watch_time_minutes; avg_view_duration_s; avg_view_ratio; engagement; engagement_rate; follower_gain }[]` – all targets of a post side by side from the stored snapshots (null where a platform has no such number). `views_24h` = latest snapshot within 24 h of publishing, `engagement` = likes + comments + shares + saves, `engagement_rate` = engagement / views, `avg_view_ratio` = average view duration / video length, `follower_gain` = followers gained by the **whole channel** since publishing (not attributable to this post alone) |

### Insights – `analytics.view` and `post.view` (on the channel)

Both endpoints are derived from post data, so they only use channels where the caller holds both permissions
(best-times: `403` otherwise; hashtags: such channels are left out).

Computed from the Hub's own metric snapshots of the last 12 months. A published target's metrics are taken at
about 7 days after publishing (latest snapshot within 7 days, else the first one after), views scaled to a 7-day
age; targets younger than 48 h or without snapshots have no score. `score = 0.7 × views / channel median +
0.3 × engagement rate / channel median` (engagement = (likes + comments + shares) / views), so 1.0 is a typical
post of the channel. Weekdays are ISO (1 = Monday), hours Berlin local time.

```ts
type Confidence = 'low' | 'medium' | 'high';      // < 3, 3–5, ≥ 6 supporting posts
type Recommendation = { weekday: number; hour: number; score: number; confidence: Confidence; posts: number; source: 'own_data' | 'default' };
```

| Method & path | Response |
|---|---|
| `GET /api/insights/best-times/:channel_id` | → `{ channel: ChannelRef; source: 'own_data' \| 'mixed' \| 'defaults'; note: string; sample_size: number; published: number; buckets: { weekday; hour; posts; score; confidence }[]; recommendations: Recommendation[] }` – up to 5 recommendations. ≥ 12 scored posts: own data only; 4–11: own data topped up with platform defaults (`mixed`); fewer: platform defaults (`note` says so in German). Own recommendations smooth over neighbouring hours and are shrunk towards 1.0 |
| `GET /api/insights/best-times/:channel_id/next?after=&min_gap_hours=` | → `{ at: string; local: string; weekday; hour; score; confidence; source; note }` – the earliest hour after `after` (default now) among the recommendations within 10 % of the best score, at least `min_gap_hours` (default 3) away from other planned posts on the channel; `409` if nothing fits within 14 days |
| `GET /api/insights/hashtags?channel_id=&platform=&q=&limit=` | → `{ sample_size: number; note: string; tags: { tag: string; uses: number; scored_uses: number; score: number \| null; avg_engagement_rate: number \| null; total_views: number; channels: number; last_used_at: string }[] }` – hashtags from published texts (per-platform description, else the post description), `q` = prefix (with or without `#`), `limit` 1–100 (default 20). Sorted by `score`, shrunk towards 1.0 for rarely used tags |

### Public

`GET /public/media/:id?exp=&sig=` – time-limited signed download URL that the Hub hands to Instagram and TikTok
(photo posts). Not for clients.

## Agents & automation

### API tokens

Personal access tokens for scripts and the CLI (`human`) or for agents (`agent`). Any logged-in user manages their
own; no extra permission is needed. The token is returned **once**, only its SHA-256 hash is stored.

```ts
type ApiToken = {
  id: string; name: string; kind: 'human' | 'agent';
  scopes: string[] | null;          // permission keys; null = everything the user may do
  created_at: string; expires_at: string | null; last_used_at: string | null;
  oauth_client: string | null;      // name of the MCP client for tokens issued via OAuth (they show up here too)
};
```

| Method & path | Body → Response |
|---|---|
| `GET /api/me/tokens` | → `ApiToken[]` (newest first) |
| `POST /api/me/tokens` | `{ name, kind?: 'human' \| 'agent' (default human), scopes?: string[], expires_at?: string }` → `201 ApiToken & { token: string }`. Scopes must be permissions the user holds (globally or on a channel), else `400`; at least one. `expires_at` in the future, at most one year; absent = never. Only with a login session (a token cannot create tokens → `403`). Audit `token.create`. |
| `DELETE /api/me/tokens/:id` | → `204`, the token stops working immediately (for OAuth tokens this ends the MCP connection, including its refresh token). Audit `token.revoke`. |

Scopes narrow, never widen: if the user later loses a permission, the token loses it too. A scoped token never
counts as admin unless it carries every permission.

### Commands

The command registry is the single list of actions for agents (MCP), the `fanout` CLI and the Studio command
palette. Executors call the same code as the REST endpoints, so every permission check and validation is identical.

```ts
type CommandInfo = {
  name: string;                     // dot-separated, e.g. "post.schedule"
  title: string; description: string;                 // German
  risk: 'read' | 'write' | 'publish' | 'destructive';
  permissions: string[];            // required permission(s)
  permission_mode: 'any' | 'all';   // one of them is enough / all are needed
  channel_scoped: boolean;          // permission may be held for single channels only
  approval: 'never' | 'always' | 'if_post_released';  // when an agent's call becomes a proposal
  human_only: boolean;              // never offered to agents (deciding proposals)
  input_schema: JSONSchema;         // draft 2020-12, subschemas inlined, unknown fields rejected
  output_schema: JSONSchema;
};
```

| Method & path | Body → Response |
|---|---|
| `GET /api/commands` | → `CommandInfo[]` – only commands the caller may use (agents: without `human_only`) |
| `POST /api/commands/:name` | `{ input?: object, reason?: string }` → `200 { status: 'done', result }` or, for an agent and a command that needs approval, `202 { status: 'proposed', proposal: Proposal }`. Invalid input → `400`, unknown command → `404`, missing permission → `403`; errors of the command itself as for the REST endpoint. |

Catalog (risk in brackets; `*` = needs approval for agents):

| Area | Commands |
|---|---|
| Posts | `post.list`, `post.get`, `post.campaigns`, `calendar.list` (read) · `post.create`, `post.update`¹, `post.duplicate`, `post.submit`, `post.reject` (write) · `post.approve`*, `post.schedule`*, `post.publish_now`*, `post.unschedule`* (publish) · `post.delete`* (destructive) |
| Channels | `channel.list` (read) |
| Media & assets | `media.get`, `media.upload_info`, `asset.list`, `asset.folders` (read) · `asset.update` (write) · `asset.delete`* (destructive) |
| Templates | `template.list` (read) · `template.create`, `template.update` (write) · `template.delete`* (destructive) |
| Analytics | `analytics.summary`, `analytics.post`, `analytics.channel`, `analytics.retention`, `analytics.compare`, `analytics.best_times`, `analytics.next_slot`, `analytics.hashtags` (read) |
| Comment inbox | `comment.list` (read) · `comment.mark_done`, `comment.set_sentiment` (write) · `comment.reply`*, `comment.hide`* (publish – visible on the platform) |
| Ideas & trends | `idea.list`, `trend.list`, `trend.watchlists` (read) · `idea.create`, `idea.update`, `trend.watchlist_create` (write) · `idea.delete`* (destructive) |
| A/B tests | `abtest.list`, `abtest.get` (read) · `abtest.create`*, `abtest.cancel`* (publish – changes the live video) |
| Manual tasks | `manual_task.list` (read) · `manual_task.done` (write) |
| Series & calendar | `series.list`, `series.get`, `series.slots`, `calendar.events` (read) · `calendar.event_create` (write) |
| Post feedback | `post_comment.list` (read) · `post_comment.create`, `post_comment.resolve` (write) |

`post.create` / `post.update` also take `kind` (`video` \| `gallery` \| `youtube_community`) and `media_items`
(`{ media_id, alt_text? }[]`).
| System | `system.status` (read, `admin.access` + `audit.view`) |
| Proposals | `proposal.list`, `proposal.get` (read; agents only see their own) · `proposal.approve`, `proposal.reject` (human only) |

¹ `post.update` needs approval for agents when the post is already approved, scheduled or published.

Files are not uploaded through commands: `media.upload_info` describes the upload, which agent tokens may do directly:
`method`/`url`/`headers`/`body` create an [upload session](#upload-sessions-chunked-resumable), `steps` explain parts,
resume and completion, and `single_request` is the one-request alternative for small files (`POST /api/media?filename=…`
for post media, `POST /api/assets?filename=…` for the asset library). The returned id is then used as `media_id` in
`post.create` / `post.update`.

### Proposals (approval gate)

When the caller is an agent, commands with risk `publish` or `destructive` – and `post.update` on a post that is
already approved or scheduled – are not executed. They are stored as a proposal that a human approves or rejects.
The gate is the *only* thing that stops the agent – approval never lets it do more than it could itself:

- **On proposal:** the command's full resource check runs for the agent (post visible to it, permission on every
  channel of the post, asset ownership …). If it fails the request fails (`403`, or `404` for a post the agent
  cannot see – so no title or summary of it leaks) and no proposal is stored.
- **On approval:** the check runs again for the approver (`403` keeps the proposal open for someone else) and for
  the agent as it stands *now* (current grants ∩ token scopes). If the agent lost the right, or its token was
  revoked or expired, the proposal becomes `failed` (`409`). The command then runs as the approver with the
  **intersection** of approver's and agent's permissions.
- Humans only see others' proposals they could approve on exactly that input.

Approval runs the stored command as the approving human and is audit-logged
(`proposal.create` by the agent, `proposal.approve` / `proposal.reject` / `proposal.failed` by the human, plus the
command's own entry). Pending proposals expire after 7 days.

```ts
type Proposal = {
  id: string; command: string; input: object;
  summary: string;                  // German one-liner, e.g. "Post planen – „Herbst-Teaser“ (01.12.2026, 18:00 Uhr)" – times in Berlin time
  reason: string | null;            // the agent's reason
  requested_by: string; requested_by_name: string | null; token_id: string | null;
  status: 'pending' | 'approved' | 'rejected' | 'expired' | 'failed';
  decided_by: string | null; decided_by_name: string | null; decided_at: string | null; decision_note: string | null;
  result: unknown | null;           // command output after approval
  error: string | null;             // why the approved command failed
  created_at: string; expires_at: string;
};
```

| Method & path | Body → Response |
|---|---|
| `GET /api/proposals?status=&mine=` | → `Proposal[]` (newest first, max 200): own proposals plus – for humans – those the caller could approve or has decided |
| `GET /api/proposals/:id` | → `Proposal` |
| `POST /api/proposals/:id/approve` | `{ note? }` → `Proposal` (`approved`, with `result`). Needs the command's permission; agents → `403`; not pending → `409`. If the command fails it is `failed` and the error is returned – except a missing permission (`403`), which leaves it pending for someone else. |
| `POST /api/proposals/:id/reject` | `{ note? }` → `Proposal` (`rejected`) |

### MCP server

`POST /mcp` speaks the MCP streamable HTTP transport (stateless, JSON responses). Tools are generated from the
command catalog for the authenticated user: tool name = command name with `_` instead of `.` (`post_create`,
`proposal_list`, …), German descriptions, the input schema of the command, annotations (`readOnlyHint`,
`destructiveHint`). Tools that may need approval get an extra optional argument `approval_note` (the reason shown to
the approver); such a call returns a text saying it is waiting for approval plus the proposal as JSON. Command
errors come back as tool results with `isError: true` and the German message.

Authentication: `Authorization: Bearer <token>` only (OAuth access token, agent token or personal token – never the
session cookie). **Every MCP call counts as an agent call**, whatever the token kind. Without a valid token the
answer is `401` with `WWW-Authenticate: Bearer resource_metadata="https://<hub>/.well-known/oauth-protected-resource/mcp"`
(plus `error="invalid_token"` for a bad token), which lets MCP clients start the OAuth flow.

**Connecting Claude:** in claude.ai (Settings → Connectors → Add custom connector) or Claude Desktop add the URL
`https://<hub>/mcp` (the Hub's `PUBLIC_BASE_URL` + `/mcp`). The client registers itself, the browser opens the Hub's
consent page, you log in with your Fanout account and allow access. The connection then appears under
`GET /api/me/tokens` (`oauth_client`) and can be revoked there. For clients without OAuth (scripts, Claude Code
with a header), create an agent token and send it as `Authorization: Bearer fanout_agt_…`.

### Local MCP server and CLI (`fanout`)

`crates/cli` builds the `fanout` binary (see its README). It uses only the endpoints above: `fanout login <hub>` runs
the OAuth flow below as a public client with a loopback redirect (`http://127.0.0.1:<port>/callback`) and keeps the
resulting **agent token** (plus refresh token) in the OS keyring; `fanout login <hub> --token` stores a pasted PAT
instead. Hub subcommands come from `GET /api/commands` and run through `POST /api/commands/:name`; uploads use
`POST /api/media` / `POST /api/assets`. `fanout mcp` is a stdio MCP server for Claude Desktop / Claude Code that
offers the same tool names as `/mcp` (only with an agent token, so the approval gate applies) plus local media tools
limited to folders allowed with `fanout config allow-folder`. The Studio lists tokens, creates them (shown once) and
decides proposals with the endpoints of this section.

### OAuth 2.1 for MCP connectors

The Hub is its own authorization server (paths under `/oauth2/`; `/oauth/:platform/callback` stays the platform login).

| Method & path | Description |
|---|---|
| `GET /.well-known/oauth-protected-resource` (also `…/mcp`) | RFC 9728: `{ resource: "<base>/mcp", authorization_servers: ["<base>"], bearer_methods_supported: ["header"], scopes_supported: ["fanout"] }` |
| `GET /.well-known/oauth-authorization-server` | RFC 8414 metadata: endpoints below, `response_types_supported: ["code"]`, `grant_types_supported: ["authorization_code", "refresh_token"]`, `code_challenge_methods_supported: ["S256"]`, `token_endpoint_auth_methods_supported: ["none"]` |
| `POST /oauth2/register` | RFC 7591 dynamic client registration (public clients): `{ client_name?, redirect_uris: string[] }` → `201 { client_id, client_name, redirect_uris, grant_types, response_types, token_endpoint_auth_method: "none", client_id_issued_at }`. Redirect URIs: `https`, `http` only for `localhost`/`127.0.0.1`/`[::1]`, or a private-use scheme of a desktop app; no fragment; at most 10. Clients that never got a token are removed after a day. |
| `GET /oauth2/authorize?response_type=code&client_id=&redirect_uri=&code_challenge=&code_challenge_method=S256&state=&scope=&resource=` | German consent page (client name, the return host shown prominently, the logged-in user – or e-mail/password fields). PKCE S256 is required. Because the session cookie is `SameSite=Strict`, the page reloads itself once from the Hub's own origin to see it. Missing/unknown client or a `redirect_uri` that is not exactly one of the client's registered URIs → `400` error page, **never a redirect**; only once client and redirect URI are verified are further errors (`unsupported_response_type`, missing PKCE) sent back with `error=` |
| `POST /oauth2/authorize` | the consent form (`application/x-www-form-urlencoded`, same-origin check as for cookie writes, login limits as `POST /api/auth/login`) → `303` to `redirect_uri?code=…&state=…&iss=…` or `?error=access_denied`. Codes are single use and valid 10 minutes. Audit `oauth.authorize`. |
| `POST /oauth2/token` | form body. `grant_type=authorization_code` with `code`, `redirect_uri`, `client_id`, `code_verifier`; `grant_type=refresh_token` with `refresh_token`, `client_id` → `{ access_token, token_type: "Bearer", expires_in: 3600, refresh_token, scope }` (`Cache-Control: no-store`). Refresh tokens last 30 days and rotate on every use (the old one stops working; the connection keeps its token id, so its proposals stay valid). Errors per RFC 6749 (`invalid_grant`, `invalid_client`, `unsupported_grant_type`). |

`scope` may list permission keys (space-separated) to narrow the connection; anything else (e.g. `fanout`) means
everything the user may do. Issued access tokens are agent tokens bound to the consenting user.


## Plattform-Setup (neue Berechtigungen)

- **Instagram – Kommentare** (erster Kommentar, Kommentar-Postfach): Berechtigung **`instagram_manage_comments`**
  in der Meta-App aktivieren (für fremde Konten per App Review), in der Facebook-Login-for-Business-Konfiguration
  auswählen und den Kanal **neu verbinden**. Bild-/Karussell-Posts brauchen nur `instagram_content_publish`.
- **TikTok – Foto-Posts** (`PULL_FROM_URL`): im TikTok-Developer-Portal unter *URL properties* die Domain von
  `PUBLIC_BASE_URL` (DNS-Signatur) oder den URL-Präfix `https://<hub-domain>/public/media/` verifizieren. HTTPS
  Pflicht, keine Weiterleitungen. Sonst Fehler `url_ownership_unverified`.
- **YouTube**: nichts Neues – `youtube.force-ssl` deckt Kommentare, Titel- und Thumbnail-Wechsel ab. Eigene
  Thumbnails brauchen einen verifizierten Kanal. Quota beachten: Trend-Suchen 101 Einheiten je Begriff und Tag,
  A/B-Tests ~101 je Wechsel, jede Antwort/Moderation 50.
