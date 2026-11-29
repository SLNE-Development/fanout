---
name: fanout
description: Plan, produce and publish short and long videos for YouTube, TikTok and Instagram with Fanout (the team's own social upload suite). Use whenever the user talks about Fanout, posts, drafts, the content calendar, scheduling or publishing videos, approvals/proposals, channel stats or weekly reports, or wants local video work done (cutting clips, subtitles, shorts from a long video, music, thumbnails) through the Fanout MCP tools.
---

# Fanout

Fanout is the team's tool for planning one video and publishing it on **YouTube, TikTok and Instagram** at once.
You reach it through MCP tools – either the Hub connector (`https://<hub>/mcp`, Hub tools only) or the local
server `fanout mcp` (Hub tools **plus** local media tools on the user's computer). Talk to the user in
**German** unless they write in another language.

## Core concepts (read before acting)

- **Post** = one video with title, description, optional campaign, media (the uploaded file), cover and
  **targets**. A **target** = one channel (YouTube/TikTok/Instagram account) with platform options and an
  optional own time. Effective time = `target.scheduled_at ?? post.scheduled_at`.
- **Channels**: `channel_list` gives ids and platforms. Never guess channel ids.
- **Post status**: `draft` → `in_review` (submitted) → `approved` → `scheduled` → `publishing` → `published`
  (or `partially_failed` / `failed`). Editing an approved post sets it back to `draft`.
- **Approval gate**: you act as an *agent*. Approving, scheduling, publishing, unscheduling and deleting – and
  changing an already approved or scheduled post – are **not executed**; they create a **proposal** that a
  human approves in Fanout (Studio, admin or mobile). Always pass a short German `approval_note` that says why.
  Check the outcome with `proposal_get` / `proposal_list`. Never claim something is scheduled or published
  until the proposal is `approved` and `result` confirms it.
- **Series / formats**, **best time**, **hashtag recommendations**: use them when the Hub offers the commands
  (look at the tool list); otherwise follow `references/platforms.md`.
- **Media** is uploaded as a file (`upload_file`, or `create_draft_from_file`), never pasted into a command.
  The returned id is `media_id`.

See `references/concepts.md` for statuses, options and the proposal lifecycle in detail.

## Tools – which one for what

| Goal | Tools |
|---|---|
| Orientation / something fails | `fanout_status` (login, allowed folders, ffmpeg, models, local AI) |
| Look things up | `channel_list`, `post_list`, `post_get`, `calendar_list`, `post_campaigns`, `template_list`, `asset_list` |
| Create / change drafts | `create_draft_from_file` (local video → upload → draft), `post_create`, `post_update`, `post_duplicate`, `post_submit` |
| Needs approval | `post_approve`, `post_schedule`, `post_publish_now`, `post_unschedule`, `post_delete`, `asset_delete`, `template_delete` (+ `approval_note`) |
| Numbers | `analytics_summary`, `analytics_post`, `analytics_channel` |
| Inspect local media | `media_probe`, `media_analyze` (silence, loudness, beats, scenes, best moments), `media_beats`, `media_frames` (you *see* the frames) |
| Speech | `transcribe` (local whisper, word timestamps, srt/vtt/ass), `cut_suggestions` (filler words, pauses) |
| Edit / render | `render_project` (Fanout project JSON → platform file, burns in `subtitles` with `burn_in`) – format in `references/project-format.md` |
| Video from clips | `make_video` (analyse → best moments → music → beat cut → subtitles/SFX → project → render) |
| Music & SFX | `synth_presets`, `synth_instantiate_preset`, `synth_render` (WAV + beat grid), `synth_sfx`, `synth_docs` |

Local tools only read and write inside folders the user allowed (`fanout config allow-folder <ordner>` in a
terminal) and the Fanout cache. If a path is refused, tell the user exactly that command – you cannot allow
folders yourself. Results without an `output` go to the cache; report the returned paths.

## Workflows

Detailed step lists with tool calls are in `references/workflows.md`. In short:

1. **„Plane diese Clips für nächste Woche“** – `channel_list` + `calendar_list` (next Monday–Sunday) →
   probe the clips → propose a slot plan (platform-fitting times, no two posts on one channel within ~4 h,
   respect series) and *show it to the user first* → `create_draft_from_file` per clip with captions per
   platform → `post_submit` → `post_schedule` with `approval_note` → summarise the proposals.
2. **„Mach mir ein Video aus diesen Clips“** – `make_video` does it in one call (direction, length, style,
   optional subtitles and SFX) and reports each step; check the result with `media_frames`, then
   `create_draft_from_file`. For a hand-made story: probe/analyze, `media_frames`, music with
   `synth_instantiate_preset` + `synth_render`, cut on `grid.bars_ms`, `render_project` (`preview` first).
3. **„Untertitel + Shorts aus langem Video“** – `transcribe` (formats `srt` + `ass`), `cut_suggestions`,
   choose 3–5 highlights (15–60 s, strong hook in the first 2 s, complete thought), one project per short
   (9:16 crop, burned-in ASS subtitles), render `shorts`/`reels`/`tiktok`, create drafts.
4. **„Wochenreport“** – `analytics_summary` for the last 7 days (and the previous period it returns),
   `calendar_list` for what was published, `analytics_post` for the top 3 → a short German report: totals
   with change in %, best/worst post and why (hook, length, time), 3 concrete recommendations.

## Rules (the team fills in `references/brand-voice.md`)

- Follow the brand voice and the do/don't lists in `references/brand-voice.md` for every caption, title and
  hashtag set. If it still contains placeholders (`<…>`), ask the user for tone before writing.
- Write platform-specific texts (limits and conventions in `references/platforms.md`); don't copy one caption
  to all three platforms.
- Never publish or schedule without the approval gate; never try to work around a proposal (e.g. by
  deleting and recreating a post). If a proposal is rejected, read `decision_note` and adapt.
- Don't invent numbers, dates, people or claims. Ask when channel, date or media is unclear.
- Before creating more than 3 posts or proposals in one go, show the plan and get a yes.
- Mark AI-generated media where platforms require it (YouTube `contains_synthetic_media`, TikTok `is_aigc`,
  Instagram `is_ai_generated`) – synthesized music alone does not count; generated visuals or voices do.
