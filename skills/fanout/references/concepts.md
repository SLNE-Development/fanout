# Fanout concepts in detail

## Posts and targets

```
Post { id, title, description, campaign, status, media, cover, scheduled_at, created_by, approved_by, targets[] }
Target { id, channel { id, platform, display_name }, options, scheduled_at, status, remote_url, error, published_at }
```

- One post = one video, published to several channels. Per-platform texts go into the target `options`
  (`description` overrides the post description for that platform; YouTube also `title`, `tags`).
  A target may also get its own file, `targets[].media_id` (e.g. 16:9 for YouTube, 9:16 for TikTok); without it
  the target publishes the post's `media_id`. A new post video clears these own files; editing an approved post
  (also its videos) sends it back to `draft` for a new approval.
- `cover`: `{"kind":"frame","time_ms":1200}` (a frame of the video) or `{"kind":"image","media_id":"…"}`
  (JPEG/PNG/WebP ≤ 2 MB, uploaded with `upload_file`).
- `scheduled_at` on a draft is only the *wish*; `post_schedule` makes it binding.
- Replacing `targets` in `post_update` replaces all of them – send the full list.

## Statuses

| Post status | Meaning | Typical next step |
|---|---|---|
| `draft` | being prepared | `post_update`, `post_submit` |
| `in_review` | waiting for a reviewer | human approves/rejects; rejection → `draft` |
| `approved` | content is fine | `post_schedule` (proposal) |
| `scheduled` | will publish at the effective time | wait; `post_unschedule` (proposal) to take back |
| `publishing` | upload in progress | wait |
| `published` / `partially_failed` / `failed` | done; check target `error` | `post_get`, retry is a human action |

Target statuses: `pending`, `scheduled`, `uploading`, `processing`, `published`, `failed`.
YouTube targets upload right away as private and are released by YouTube at `publishAt`; TikTok and Instagram
are published by the Hub at the effective time.

## Platform options (defaults are filled in by the Hub)

- **YouTube**: `title` (≤ 100), `description` (≤ 5000), `privacy` `private|unlisted|public`, `category_id`
  (default `"22"`), `playlist_id`, `tags[]`, `language`, `made_for_kids`, `notify_subscribers`,
  `contains_synthetic_media`, `captions[] { media_id, language, name }` (uploaded .srt/.vtt ≤ 1 MB).
- **TikTok**: `description` (≤ 2200), `privacy_level` (one of the creator's options, default
  `PUBLIC_TO_EVERYONE`), `disable_comment|duet|stitch`, `brand_content_toggle`, `brand_organic_toggle`,
  `is_aigc`.
- **Instagram**: `description` (≤ 2200), `media_type` `REELS|STORIES`, `share_to_feed`, `collaborators[]`
  (≤ 3), `user_tags[]`, `trial_reel`, `is_ai_generated`.

## Approval gate and proposals

You call Fanout as an **agent**. These calls do not run but return a proposal:
`post_approve`, `post_schedule`, `post_publish_now`, `post_unschedule`, `post_delete`, `asset_delete`,
`template_delete`, and `post_update` on a post that is already approved, scheduled or published.

```
Proposal { id, command, input, summary, reason, status: pending|approved|rejected|expired|failed,
           decided_by_name, decision_note, result, error, expires_at }
```

- Always give `approval_note` (German, one sentence: what and why, e.g. „Wochenplan KW 49: Dienstag 18 Uhr,
  beste Zeit für TikTok laut Analytics“).
- Pending proposals expire after 7 days. `failed` means the approved command could not run (`error`).
- You only see your own proposals. Humans approve in the Studio („Vorschläge“), the admin UI or the mobile
  app. Never ask the user for credentials to approve on their behalf.
- The gate never lets you do more than the user could: if you lack a permission, the call fails with 403.

## Campaigns, series, templates

- `campaign` groups posts (`post_campaigns` lists them). Use the existing name exactly.
- Templates (`template_list`): `kind: text` (text blocks for descriptions) and `kind: hashtags` (hashtag sets).
  Prefer the team's sets over inventing hashtags.
- Series / recurring formats, occasions, best-time and hashtag-recommendation commands exist once the Hub
  ships them – check the tool list (`series_*`, `calendar_*`, `analytics_*`).

## Files and folders (local server)

- Local tools only see folders the user allowed (`fanout config allow-folder <ordner>`) and the Fanout cache.
  `fanout_status` lists them. You cannot change that list.
- Outputs without `output` land in the cache (`…/de.fanout.studio/cli/{renders,frames,subtitles,music}`);
  existing files outside the cache are never overwritten – pick a new file name.
- Whisper models download once (`download_model: true`); ask before downloading `medium` or larger.
