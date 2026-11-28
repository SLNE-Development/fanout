# Backlog (selected 2026-11-28)

Status: `[ ]` open · `[x]` done. Owner tags refer to the work packages below. Details per item: ideas list.

## Wave 1 – foundations (parallel)

**U1 – shared UI + admin** (`packages/ui` existing files, `apps/admin`)
- [ ] Shared building blocks instead of copies: toast, menu, confirm (promise API + pending/error), chips,
      loading/error/empty states, copy button (clipboard fallback), navigation guard hook, notice
- [ ] Consistent dates: relative with exact date in tooltip (`packages/ui/src/format.ts`)
- [ ] Type-scale and colour tokens instead of pixel values, real `danger` button variant, theme-safe tints
- [ ] Admin: unsaved role changes lost · form errors · copy buttons · risky one-click actions ·
      consistent page frame · German instead of tech codes · errors look like empty data · role matrix

**U2 – Studio polish** (`apps/studio/src` except toast/menu/confirm, new form controls in `packages/ui`)
- [ ] No spinner flicker · upload status stuck / draft retry · "Neuer Post" navigation · sync indicator ·
      optimistic inputs · read-only fields · small logic bugs
- [ ] API terms out of the UI · replace native controls (select, date/time, slider, radio, template menu) ·
      spacing & widths · distinguishable channels · same navigation everywhere · calendar · analytics ·
      asset library · command palette · wording

**H1 – Hub commands & agents** (`hub/src/commands`, `hub/src/mcp`, OAuth server, migration 0004)
- [x] Command registry as single source · approval gate for agent actions · Hub MCP server (OAuth) · PATs

**H2 – Hub collaboration** (migration 0005)
- [ ] Timecode comments · series & recurring formats · calendar occasions (+ German holidays, reminders) ·
      Discord & Slack notifications · best posting time · hashtag recommendations · `posts.project`

**H3 – Hub platforms** (migration 0006)
- [ ] Instagram carousels & image posts · TikTok photo carousels · YouTube community posts (reminder +
      hand-off, no public API) · first comment · comment inbox backend (YouTube, Instagram) · title/thumbnail
      A/B tests (rotation) · trend radar · retention data for "drop-off with frame" · cross-platform compare

**M1 – crates/media**: ffmpeg management, probe, analysis (silence, loudness, beats/onsets, energy, scenes,
frames, sharpness), Project model + renderer with encoding presets, ducking, loudnorm, denoise, zoom,
reframe crop, intro/outro, watermark, overlays/B-roll, subtitle burn-in

**T1 – crates/transcribe + crates/localai**: whisper.cpp with word timestamps, model download, SRT/VTT/ASS
(karaoke styles); local LLM client with prompts (captions per platform, hashtags, titles, chapters,
sentiment, highlight scoring for long→shorts, filler words)

**S1 – crates/synth**: synth + drum sequencer DSL, WAV render, style presets & pattern library, sound
design FX (riser, impact, whoosh) aligned to markers, beat grid export

## Wave 2 – features on top (parallel, after wave 1 is merged)

- [x] **C1** `fanout` CLI + local MCP server (`fanout mcp`) + Claude skill "Fanout" + Studio "Mit Claude verbinden"
- **E1** Studio editor: timeline (trim/split/join), render + platform encoding, intro/outro/watermark,
  music with auto-ducking, audio optimisation, safe-zone overlay
- **E2** Studio subtitles: auto subtitles, editor, brand styles/karaoke, burn-in / caption upload; pauses &
  filler-word cut suggestions
- **E3** Studio effects: auto-reframe 16:9→9:16, zoom & jump-cut effects, B-roll suggestions
- **A1** Studio AI: caption generator, hashtag recommendations UI, thumbnail generator, A/B test UI,
  long→shorts
- **A2** Studio music: synth UI, beat-synced auto-cut, "make me a video" from clips, sound design to cuts
- **P1** Studio planning & community UI: comments, series, occasions, best time, first comment, comment
  inbox, trend radar, compare & drop-off analytics, carousels / photo posts / community posts in composer,
  notification settings (admin)
- **MO** Mobile PWA (`apps/mobile`): review queue, watch clips, approve/reject, timecode comments
- **U3** Migrate Studio to the shared toast/menu/confirm/dates from U1

## Wave 3 – integration

- [ ] Full review, CI green on all jobs, docs, one Studio release
