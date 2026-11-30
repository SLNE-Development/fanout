# Workflows

Every workflow starts with `fanout_status` when you are not sure the local server, the folders or the Hub
login are ready. Show plans before creating many objects; summarise at the end (what was created, which
proposals wait for whom, file paths).

## 1. „Plane diese Clips für nächste Woche“

1. `channel_list` → which channels exist (ids, platform, status; skip `expired` and say so).
2. `calendar_list` with next Monday 00:00 → following Monday 00:00 (user's time zone, ISO 8601 UTC) → what is
   already planned. Also `post_list status=draft` – maybe drafts exist for these clips.
3. For each clip: `media_probe` (duration, orientation). Vertical ≤ 60 s → Shorts/Reels/TikTok; horizontal or
   longer → YouTube (plus a vertical cut-down later, see workflow 3).
4. Pick slots: use best-time / analytics if available (`analytics_summary` top posts and their times),
   otherwise `references/platforms.md`. Max one post per channel per slot, ≥ 4 h apart, series on their usual
   weekday.
5. **Show the plan** (table: Tag, Uhrzeit, Clip, Kanäle, Titel) and wait for a yes or changes.
6. Per clip: write platform texts (brand voice!), then `create_draft_from_file` with `channel_ids`,
   `options_by_channel` (YouTube title/tags/privacy, TikTok privacy_level, Instagram media_type REELS) and
   `scheduled_at` = the slot.
7. `post_submit` per post, then `post_schedule` with `scheduled_at` and `approval_note`
   („Wochenplan KW 49, Slot Di 18:00“).
8. Report: drafts with links/ids and the pending proposals; tell the user to approve them in Fanout
   (Studio → Vorschläge).

## 2. „Mach mir ein Video aus diesen Clips“

**Fast path – `make_video`** (same pipeline as „Aus Clips erstellen“ in the Studio): one call with `clips`,
`direction` (`tiktok`/`reels`/`shorts`/`youtube`), `seconds`, `style` (`auto` or a preset) and `prompt`.
It analyses the clips, picks the sharpest best moments without duplicates, generates music fitted to the
length, cuts on the bars (every 2 beats in drops), adds beat markers, optional subtitles from speech
(`subtitles`, needs the whisper model – ask before `download_model`) and whoosh SFX at the cuts
(`sound_design`), writes the project JSON and renders it (`render: false` for only the project). Check the
`steps` report (e.g. „mittig zugeschnitten“ – face tracking only exists in the Studio's „Effekte“ panel) and
look at the result with `media_frames`. Then `create_draft_from_file` with `render.output`, and `upload_file`
(`target: asset`) for the music if the team should reuse it. Use the manual steps below when the user wants
a specific story, hook text or order.

Manual:

1. `media_probe` all clips; `media_analyze` (moments, scenes, loudness) on the longer ones.
2. `media_frames` (count 6) per clip to *see* the content; describe what you found and agree on a story
   (hook in the first 2 s, 3–5 beats, call to action) and a target platform/length.
3. Music (optional): `synth_presets` → `synth_instantiate_preset` with `seconds` = target length and a fitting
   style (`lofi_chill` for tutorials, `pop_corporate` for product, `techno_driving` for action) →
   `synth_render` (keep `grid`). Cut clip boundaries onto `grid.bars_ms` (or `beats_ms` for fast cuts).
4. Build the project (`references/project-format.md`): clips with `in_ms/out_ms`, 9:16 `crop` for vertical
   targets, a hook text overlay for the first 2–3 s, music with `duck: true` and −14…−18 dB, optional
   `synth_sfx` whoosh/impact at cuts as `sfx` track.
5. `render_project` preset `preview` → `media_frames` on the result to check framing → render the real preset
   (`shorts`, `reels`, `tiktok` or `youtube`) into an allowed folder or the cache.
6. Offer `create_draft_from_file` with the rendered file.

## 3. „Untertitel + Shorts aus langem Video“

1. `transcribe` with `formats: ["srt", "ass"]` (ask before `download_model` for larger models).
   Upload the `.srt` with `upload_file` and add it as YouTube `captions` if the long video is a post.
2. `cut_suggestions` → offer to remove `high` fillers and long pauses (ask for `low` ones).
3. Highlights: read the transcript (segments with times) and `media_analyze` moments; choose 3–5 segments of
   15–60 s that start with a strong first sentence, contain one complete idea and end cleanly. Show the list
   (Start–Ende, Hook, warum) and let the user choose.
4. Per short: project with the segment as clip, 9:16 crop following the speaker (check with `media_frames`),
   subtitles as `project.subtitles` (cues with words, `burn_in: true`, style e.g. `karaoke_mode: "word_pop"`,
   big, centred-low) – `render_project` burns them in for `shorts`/`reels`/`tiktok` – hook overlay, optional
   music. In the Studio, „Long → Shorts“ does this with face tracking and the channel's subtitle style.
5. Render `shorts` / `reels` / `tiktok`, then drafts with per-platform captions (same series/campaign as the
   long video, reference it in the text).

## 4. „Wochenreport“

1. `analytics_summary` with `from` = 7 days ago, `to` = yesterday (dates `YYYY-MM-DD`). It returns
   `previous_totals` for the same-length period before.
2. `calendar_list` / `post_list status=published` for what went out; `analytics_post` for the top 3 and the
   weakest post.
3. Write a short German report:
   - **Zahlen**: Aufrufe, Likes, Kommentare, Shares, Follower je Plattform mit Veränderung in % zur Vorwoche.
   - **Top & Flop**: beste/schwächste Posts mit Vermutung warum (Hook, Länge, Uhrzeit, Thema) – als Vermutung
     kennzeichnen.
   - **Nächste Woche**: drei konkrete Empfehlungen (Format, Uhrzeit, Thema), keine Floskeln.
4. Do not invent numbers that the tools did not return; say when data is missing (e.g. last sync time).
