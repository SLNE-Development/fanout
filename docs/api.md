# Fanout Hub – HTTP API

Base URL in development: `http://localhost:8080`. All bodies are JSON (`snake_case`) unless stated otherwise.
Ids are UUID strings, timestamps RFC 3339 UTC strings (`2026-11-27T17:00:00Z`), dates `YYYY-MM-DD`.

## Authentication

- **Studio (desktop)** sends `Authorization: Bearer <token>` (token from `POST /api/auth/login`).
- **Admin UI (browser)** relies on the `fanout_session` cookie that login sets (HttpOnly, SameSite=Strict).
- Both work on every endpoint. A missing/invalid session → `401`; missing permission → `403`.
- Cookie-authenticated writes (anything but `GET`/`HEAD`/`OPTIONS`) need an `Origin` equal to the origin of `PUBLIC_BASE_URL` (or `Sec-Fetch-Site: same-origin`), otherwise `403`; further origins (e.g. the Vite dev server `http://localhost:5173`) can be allowed via `EXTRA_ALLOWED_ORIGINS` (comma-separated). Bearer requests are not affected.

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
| Analytics | `analytics.view`, `analytics.export` |
| Channels | `channel.view`, `channel.manage` |
| Planning | `planning.manage` (series and calendar entries; seeded for `publisher` and `editor`) |
| Admin | `admin.access`, `user.manage`, `role.manage`, `audit.view`, `integration.manage` (Discord/Slack webhooks; only `admin` by default) |

The built-in role `admin` always has every permission. Built-in roles: `admin`, `publisher`, `editor`, `analyst`, `viewer`.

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
type WebhookEvent = 'post_published' | 'post_failed' | 'review_requested' | 'proposal_created' | 'reminder';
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
(`reminder`) and by the agent approval gate (`proposal_created`, via `fanout_hub::notify::proposal_created`).
Sent/failed rows are deleted after 30 days.

### System – `audit.view`

```ts
type Job = {
  id: string; kind: 'publish' | 'metrics_sync' | 'media_cleanup' | 'notify' | 'calendar_reminders';
  status: 'queued' | 'running' | 'done' | 'failed';
  run_at: string; attempts: number; last_error: string | null; updated_at: string;
  post: { id: string; title: string } | null; channel: ChannelRef | null;
};
type AuditEntry = { id: number; at: string; actor: UserRef | null; action: string; target: string | null; detail: unknown };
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
| `POST /api/media?filename=&duration_ms=&width=&height=` | **raw file bytes** as body, `Content-Type` = file type → `Media`. Allowed: video (`video/mp4`, `quicktime`, `webm`, `x-m4v`), image (`image/jpeg`, `png`, `webp`, `gif`) or subtitle by extension (`.vtt` → `text/vtt`, `.srt` → `application/x-subrip`, type forced); else `400`. Optional total cap `MEDIA_QUOTA_BYTES` (`409` when full). Max size `MAX_UPLOAD_BYTES` (default 4 GiB). |
| `GET /api/media/:id/content` | → file bytes (`post.view`; only own uploads or media of a post the caller can view, else `404`). Served with `Content-Security-Policy: sandbox; default-src 'none'`; everything except video/image as `attachment`. |

### Posts

```ts
type PostStatus = 'draft' | 'in_review' | 'approved' | 'scheduled' | 'publishing' | 'published' | 'partially_failed' | 'failed';
type TargetStatus = 'pending' | 'scheduled' | 'uploading' | 'processing' | 'published' | 'failed';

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
};
type TikTokOptions = {
  description?: string;
  privacy_level: string;           // one of creator-info privacy_level_options
  disable_comment: boolean; disable_duet: boolean; disable_stitch: boolean;
  brand_content_toggle: boolean; brand_organic_toggle: boolean; is_aigc: boolean;
};
type InstagramOptions = {
  description?: string;
  media_type: 'REELS' | 'STORIES';
  share_to_feed: boolean;
  location_id?: string | null;
  collaborators: string[];         // usernames, max 3
  user_tags: string[];             // usernames
  audio_name?: string | null;
  trial_reel: boolean;             // show to non-followers first
  trial_graduation: 'MANUAL' | 'SS_PERFORMANCE';   // default MANUAL; only used with trial_reel
  is_ai_generated: boolean;        // default false
};

type Target = {
  id: string; channel: ChannelRef;
  options: YouTubeOptions | TikTokOptions | InstagramOptions;
  scheduled_at: string | null;     // per-channel override; effective time = target.scheduled_at ?? post.scheduled_at
  status: TargetStatus; remote_id: string | null; remote_url: string | null;
  error: string | null; published_at: string | null;
};
type Post = {
  id: string; title: string; description: string; campaign: string | null;
  status: PostStatus;
  media: Media | null;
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
  media_id?: string | null;
  cover?: Post['cover'];
  scheduled_at?: string | null;
  project?: Project | null;        // null clears
  series_id?: string | null;       // must exist (400)
  episode?: number | null;         // 1 … 100000
  targets: { channel_id: string; options: Target['options']; scheduled_at?: string | null }[];
};
```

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
| `POST /api/posts/:id/schedule` | `post.publish` on every target channel | `{ scheduled_at?: string \| null }` (null/absent = now) → `Post` (`scheduled`). Needs status `approved`, or the caller also holds `post.approve`. Requires media. Referenced media (video, cover, captions) must be the caller's own upload or already used by a post they can view (`403`). |
| `POST /api/posts/:id/unschedule` | `post.publish` | → `Post` (post must be `scheduled`/`publishing`, else `409`; only targets with status `scheduled` go back to `pending` – YouTube videos already uploaded for a later release are deleted on YouTube; back to `approved` once all targets are pending) |
| `POST /api/posts/:id/targets/:target_id/visibility` | `post.visibility` | `{ privacy: 'private' \| 'unlisted' \| 'public' }` → `Target` (YouTube only, published targets) |
| `POST /api/posts/:id/targets/:target_id/retry` | `post.publish` | → `Target` (failed targets only) |

Publishing: YouTube targets upload immediately as `private` with `publishAt` (YouTube releases them); TikTok and
Instagram targets are published by the Hub's scheduler at the effective time.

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
| `POST /api/assets?filename=&folder_id=&duration_ms=&width=&height=` | `asset.upload` | **raw file bytes** → `Asset` (`409` if the quota would be exceeded) |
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

`GET /public/media/:id?exp=&sig=` – time-limited signed download URL that the Hub hands to Instagram. Not for clients.
