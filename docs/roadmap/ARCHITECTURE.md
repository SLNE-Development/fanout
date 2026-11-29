# Roadmap architecture (Nov 2026 build-out)

This document is the shared contract for the large feature batch picked in the ideas list
(https://claude.ai/artifact/2r3JWyK5N6PGjVnfWf8cAi). Every contributor (human or agent) reads it first.
`docs/roadmap/BACKLOG.md` lists the items and who owns them.

## Ground rules

- **Local AI only.** No cloud AI provider, no API key for AI. Text generation uses a local OpenAI-compatible
  endpoint (default Ollama at `http://127.0.0.1:11434/v1`, model configurable, LM Studio / llama.cpp server
  work the same). Speech-to-text uses whisper.cpp locally. Vision (faces, segmentation) runs locally in the
  WebView or in Rust. Every AI feature must degrade gracefully with a clear German hint when the local model
  is missing ("Lokale KI nicht gefunden – Ollama starten oder in den Einstellungen eine Adresse angeben").
  Claude integrations go the other way round: the user's own Claude calls Fanout through MCP / the CLI.
- **UI copy is German**, code, comments, identifiers and commit messages are **English**.
- Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Do **not** change the version in `apps/studio/package.json` (that triggers a release). Releases happen once
  at the end.
- No new technical jargon in the UI (API field names, job kinds, HTTP terms). Put that in `title` tooltips.
- Every new endpoint is documented in `docs/api.md`; every new permission is added to `hub/src/rbac.rs`
  `PERMISSIONS`, seeded sensibly in a migration and listed in docs/api.md.
- Keep resource use small: the Hub runs with 256 MB / 0.5 CPU. Heavy media work (render, transcription,
  analysis) runs **on the user's machine** (Studio / CLI), never in the Hub.

## Workspace layout

```
hub/                     Axum server (API, scheduler, MCP endpoint, OAuth server for MCP)
apps/admin/              Admin SPA served by the Hub at /
apps/mobile/             Mobile PWA served by the Hub at /m (review, approve, comment, watch)
apps/studio/             Tauri desktop app
packages/ui/             Shared React components, tokens, formatting helpers
crates/media/            ffmpeg management, probing, analysis, Project (EDL) model + renderer
crates/transcribe/       whisper.cpp transcription, model management, SRT/VTT/ASS export
crates/synth/            Synthesizer + sequencer DSL, offline WAV renderer, SFX, presets
crates/localai/          Client for the local OpenAI-compatible LLM endpoint + prompt helpers
crates/cli/              `fanout` binary: Hub commands, local media tools, `fanout mcp` (stdio MCP server)
skills/fanout/           Claude skill package (SKILL.md + references)
```

All Rust crates are members of the root `Cargo.toml` workspace (edition 2024, `version.workspace`).
The Studio (`apps/studio/src-tauri`) depends on `media`, `transcribe`, `synth`, `localai` through path deps
and exposes them as Tauri commands. The CLI depends on the same crates, so Claude Desktop / Claude Code can
do local media work through `fanout mcp` without the Studio running.

## Command registry (single source of truth)

- Lives in the Hub: `hub/src/commands/`. Each command has: `name` (dot-separated, e.g. `post.create`,
  `post.schedule`, `calendar.list`, `analytics.summary`), German `title` + `description`, JSON input schema
  (schemars), JSON output schema, required permission, `risk` (`read` | `write` | `publish` | `destructive`)
  and an executor that calls the existing service code (no HTTP round trip).
- `GET /api/commands` returns the catalog; `POST /api/commands/{name}` runs one.
- Consumers: Hub MCP endpoint (tools generated from the catalog), `fanout` CLI (subcommands from the
  catalog), Studio command palette (actions from the catalog plus local-only actions). The Studio keeps its
  typed client; `apps/studio/src/lib/commands.ts` is generated from the catalog by `pnpm gen:commands`.
- **Approval gate:** when the caller is an agent (token kind `agent`, e.g. an MCP OAuth token or a PAT
  created as agent token), commands with risk `publish` or `destructive` – and `write` commands that change
  something already approved or scheduled – are not executed. They create a **proposal** (`proposals`
  table) that a human with the needed permission approves or rejects in Studio, admin or mobile; approval
  executes the stored command as the approving human and audit-logs both.

## Auth for agents

- Personal access tokens (`/api/me/tokens`): human or agent kind, optional permission subset (scopes),
  expiry, last used, shown once. Agent actions are marked in the audit log.
- MCP OAuth (for claude.ai / Claude Desktop custom connectors): the Hub is an OAuth 2.1 authorization
  server with PKCE, dynamic client registration, `/.well-known/oauth-authorization-server`,
  `/.well-known/oauth-protected-resource`, consent page using the normal login. Issued tokens are agent
  tokens bound to the user.
- MCP transport: streamable HTTP at `/mcp` (rmcp crate).

## Project (edit decision list)

Defined in `crates/media/src/project.rs` (serde, `version: 1`), mirrored by hand in
`apps/studio/src/lib/project.ts`. Stored on the Hub as `posts.project jsonb` (nullable) so the team shares
edits; the rendered result is uploaded as the post's media. Core shape:

```
Project {
  version, canvas { width, height, fps }, duration_ms (derived),
  video: [Clip { source (local path | asset id | media id), in_ms, out_ms, speed, crop keyframes (reframe),
                 zoom keyframes, volume, transition_in }],
  overlays: [Overlay { source, start_ms, end_ms, rect, opacity, kind: image|video|text|broll }],
  audio: [AudioTrack { source, start_ms, in_ms, out_ms, gain_db, duck: bool, fade_in_ms, fade_out_ms }],
  subtitles: Option<Subtitles { cues (words with timestamps), style (SubtitleStyle), burn_in: bool }>,
  intro / outro: Option<ClipRef>, watermark: Option<Watermark>,
  audio_fx { loudness_lufs: Option<f32> (default -14), denoise: bool, dereverb: bool },
  markers: [Marker { at_ms, kind: beat|cut_suggestion|filler|silence|highlight, ... }]
}
```

`crates/media` renders a Project to a file with an encoding preset (`youtube`, `tiktok`, `reels`, `shorts`,
`master`) using ffmpeg filter graphs, reporting progress.

## ffmpeg and models

- ffmpeg/ffprobe are found in this order: path configured in settings, bundled/downloaded copy in the app
  data dir (`<data>/bin`), `PATH`. Download on first use from pinned URLs with pinned SHA-256 (verify!).
- Whisper models (`ggml-base`, `ggml-small`, `ggml-medium` …) download on demand into `<data>/models` from
  Hugging Face `ggerganov/whisper.cpp`, pinned SHA-256, with progress events.
- Face detection / segmentation for reframe and thumbnails: MediaPipe Tasks (WASM) in the Studio WebView through
  one shared loader, `apps/studio/src/lib/vision.ts` (lazy face detector / image segmenter singletons, blocks
  MediaPipe's usage logger). The runtime (JS + `.wasm`) comes from the npm package `@mediapipe/tasks-vision` and is
  bundled by Vite as hashed assets; the models (`blaze_face_short_range.tflite`, `selfie_segmenter.tflite`) live in
  `apps/studio/public/mediapipe/models/` (licences and SHA-256 in `public/mediapipe/NOTICE.md`). Everything loads
  from the app origin (CSP: `'wasm-unsafe-eval'`, `connect-src 'self'`) – no network at runtime.

## Database migrations (numbers are reserved – do not reuse)

| No.  | Owner                                   | Content |
|------|-----------------------------------------|---------|
| 0004 | Hub agents & commands                   | api tokens, oauth clients/codes for MCP, proposals |
| 0005 | Hub collaboration                       | post comments (timecode), series, calendar events, webhooks, posts.project, notification log |
| 0006 | Hub platforms                           | image media, carousels, photo posts, first comment, comment inbox, A/B tests, trends, community reminders |
| 0007+| later work                              | |

## Studio structure

- Screens in `apps/studio/src/screens/`, the composer in `screens/composer/`. New editor panels live in
  `screens/composer/editor/` as separate components; `Composer.tsx` only registers them.
- Tauri commands for local media live in `apps/studio/src-tauri/src/media.rs`, `transcribe.rs`,
  `synth.rs`, `localai.rs` (one file per crate) and are registered in `main.rs`.
- Shared components come from `@fanout/ui`; no new local copies of toast, menu, confirm, chip,
  loading/error state, copy button, select, date/time picker, slider, radio group, tabs.
