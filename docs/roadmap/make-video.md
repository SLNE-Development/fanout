# "Mach mir ein Video" – clips → finished draft

The Studio's "Aus Clips erstellen" screen (`apps/studio/src/screens/makeVideo/`) turns a handful of clips into a
beat-synced video with generated music and creates a draft post. The pipeline is a plain TS module
(`pipeline.ts`) on top of pure helpers (`screens/composer/editor/music/beatSync.ts`, unit-tested) and the local
engine commands, so the `fanout` CLI / `fanout mcp` can run the same steps with `crates/media` and
`crates/synth` directly. Everything runs on the user's machine (local only; no cloud AI). The Hub is only used to
download library clips, upload the results and create the post.

## Inputs

| field | meaning |
|---|---|
| `clips` | local paths or library assets (`{kind:"path",path}` / `{kind:"asset",id}`), any order |
| `style` | synth preset id (`techno_driving`, `lofi_chill`, …) or `auto` (keywords in `prompt`, fallback by platform) |
| `target_seconds` | wanted length (10–90 s for vertical, up to 300 s for YouTube) |
| `direction` | `tiktok` \| `reels` \| `shorts` (1080×1920) or `youtube` (1920×1080); also picks the render preset |
| `prompt` | optional text: becomes the post title/description and steers `auto` style |
| `sound_design` | whoosh/impact stem at the cuts |
| `render` / `submit` | render + upload the video as post media; submit the draft for review ("zur Freigabe") |

## Steps

1. **analyse** – `media_analyze` per clip (energy envelope, scenes, onsets, `moments` = interesting windows,
   silences, loudness). A clip that cannot be analysed is still used (its middle part).
2. **select** – `clip_sharpness` at the centre of the top 8 moments; `pickSegments` scores
   `moment.score × sharpnessFactor` (< 50 = blurry ×0.3, ≥ 300 = 1), takes the best segment of every clip first,
   then further rounds, never overlapping or nearly touching (500 ms) another segment of the same clip, until
   115 % of the target is filled. Segment length 1.2–4 s (6 s for long videos). Kept in clip order.
3. **music** – `synth_instantiate(style, {seconds: min(target, material), intensity: 0.7})`, then
   `synth_render` → WAV in `<cache>/media/synth/music-<hash>.wav` plus the beat grid (beats, bars, sections).
4. **cut** – `beatCut(segments, facts, grid, {unit: "energy", order: "energy", endMs: music length})`: cut
   points every bar, every 2 beats inside `drop`/`chorus` sections; the most energetic segments go to the
   strongest sections; each cut moves to the nearest grid point the clip's source can reach; the last clip ends
   exactly with the music.
5. **extras** – steps registered with `registerMakeVideoExtra` in `makeVideo/extras.ts`: **Auto-Reframe**
   (`editor/panels/effects/reframe.ts`, face/motion tracking for clips whose aspect differs from the canvas)
   and **Untertitel** (`editor/panels/subtitles/auto.ts`: transcription when someone speaks, the channel's
   style for the direction's platform or the shipped look, burned in for vertical formats; skipped with a
   reason when the speech model is missing or the switch is off). Errors in an extra never stop the pipeline.
6. **sound** – with `sound_design` an SFX stem from `synth_sfx` (whoosh at the cuts, impact at text overlays,
   role `sfx`), else reported as skipped.
7. **project** – canvas from `direction`, the clips, the music as track 1 (`duck: true` when the clips are
   mostly not silent, i.e. someone speaks), beat markers (`kind: beat`, downbeats `score: 1`).
8. **draft** (screen) – music uploaded to the asset library (licence note "Selbst erzeugt (Fanout Synth)", tags
   `musik`, `selbst erzeugt`, style) and the track switched to the asset; optional render with the platform
   preset and upload as post media; `POST /api/posts` with `project`; optional `POST /api/posts/:id/submit`.

## CLI/MCP mirror

`fanout media make-video <clips…>` and the local MCP tool `make_video` (`crates/cli/src/make_video.rs`) run the
same steps in Rust without the Studio. Differences: no face tracking (MediaPipe runs in the WebView), so
reframing keeps the renderer's centre crop; subtitles use the shipped look (no channel styles, which live in
the Studio settings); no draft is created – the agent calls `create_draft_from_file` with the render.

| step | Rust |
|---|---|
| analyse | `fanout_media::analysis::analyze` |
| select | `fanout_media::analysis::sharpness_at` + the `pickSegments` rules above |
| music | `fanout_synth::presets::instantiate` → `render_with` (grid in `Rendered::grid`) |
| cut | the `beatCut` rules above on `BeatGrid::{beats_ms, bars_ms, sections}` |
| reframe | none – empty `crop` = centre crop in the renderer |
| subtitles | `fanout_transcribe` (cached per file) → words mapped onto the clips → `build_cues` → `Project.subtitles`; `render_project` writes the ASS (`to_ass`) and burns it in |
| sfx | `fanout_synth::render_sfx` with markers at the cut times |
| render | `fanout_media::render` with the direction's preset |

Song text for agents: `fanout_synth::DOCS` (also `synth_docs` in the Studio) documents the format; generated
tracks keep their song text on the computer that made them, so "Musik erzeugen › Erweitert" can be edited and
re-rendered later.

## Editor counterparts

- **Musik erzeugen** – one preset fitted to the timeline, preview, "In Projekt übernehmen" (+ library upload).
- **Schnitt im Takt** – `beatCut` on the existing clips with any music track: generated (exact grid) or from the
  library (beat analysis); every beat / 2 beats / bar / energy; keep order or order by energy; one undo step.
- **Soundeffekte** – `soundDesignMarkers` at cuts and text overlays (chosen effect per kind, intensity thins
  out and quietens), optional riser into the biggest energy jump; rebuilt automatically when cuts change while
  the panel is open. The SFX stem is a local cache file (re-created on another computer by opening the panel).
