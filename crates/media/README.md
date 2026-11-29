# fanout-media

Local media engine for the Studio (Tauri commands in `apps/studio/src-tauri/src/media.rs`) and the
`fanout` CLI. It manages ffmpeg, probes and analyses media, defines the **Project** (edit decision list) and
renders projects to platform-ready files. Nothing here touches the network except the explicit ffmpeg
download.

```toml
fanout-media = { path = "../../crates/media" }
```

## Conventions

- Everything that runs ffmpeg is `async` (tokio) and takes `progress: Option<ProgressFn>` and
  `cancel: Option<&CancellationToken>`. Cancelling kills the child process and returns
  `MediaError::Cancelled`.
- `ProgressFn = Arc<dyn Fn(Progress) + Send + Sync>`; `Progress { stage, fraction (0..1 for the whole
  operation), done, total }`, `stage` ∈ `download | extract | analyse | measure | render` (snake_case JSON).
- Errors: `MediaError`, with `err.code()` giving a stable snake_case code for the Studio's German copy
  (`ffmpeg_not_found`, `ffmpeg_too_old`, `unsupported_platform`, `download_failed`, `checksum_mismatch`,
  `archive_error`, `process_failed`, `cancelled`, `parse_error`, `invalid_project`, `unresolved_source`,
  `no_video_stream`, `no_audio_stream`, `io_error`).
- All public result types implement `serde::Serialize` and can be returned from Tauri commands as is.

## ffmpeg

```rust
use fanout_media::{Ffmpeg, LocateOptions};

let opts = LocateOptions { configured: settings.ffmpeg_path, data_dir: Some(app_data_dir) };
let ff = Ffmpeg::locate(&opts).await?;                          // never downloads
let ff = Ffmpeg::ensure(&opts, Some(progress), Some(&cancel)).await?; // downloads if nothing usable
println!("{} from {:?}", ff.version.raw, ff.origin);            // origin: configured | data_dir | path
```

Lookup order: configured path (binary or folder) → `<data_dir>/bin` → `PATH`. The minimum version is
6.0; snapshots (`N-…`) count as new enough. `fanout_media::ffmpeg::download_ffmpeg(data_dir, …)` installs
the pinned build into `<data_dir>/bin` (SHA-256 verified before extraction):

| Platform | Source | Version | SHA-256 |
|---|---|---|---|
| windows-x64 | BtbN FFmpeg-Builds `autobuild-2026-10-31-12-59`, `ffmpeg-n9.0.2-39-g7adfbe40dc-win64-gpl-9.0.zip` | n9.0.2 | `693f3e22…d868b9` |
| linux-x64 | same release, `…-linux64-gpl-9.0.tar.xz` | n9.0.2 | `73e29a56…08d3` |
| macos-arm64 | ffmpeg.martin-riedl.de `arm64/1795207104_9.1` `ffmpeg.zip` / `ffprobe.zip` | 9.1 | `1f66e9a6…61ae1` / `6ef2df5f…1dbd` |
| macos-x64 | ffmpeg.martin-riedl.de `amd64/1795212433_9.1` `ffmpeg.zip` / `ffprobe.zip` | 9.1 | `35b3d82c…51f1e` / `41ca7b7c…74ad` |

Full URLs and hashes are in `src/ffmpeg/download.rs` (`pinned_builds()`). Other platforms get
`MediaError::UnsupportedPlatform` and must put ffmpeg on `PATH`. The builds are GPL.

## Probe

`fanout_media::probe(&ff, path, cancel) -> MediaInfo` returns `duration_ms`, `format_name`, `size_bytes`,
`bit_rate`, `video: Option<VideoInfo>` (codec, profile, pix_fmt, coded and **display** size, `rotation`
0/90/180/270 clockwise, `fps`, frame count), `audio: Option<AudioInfo>`, `has_audio`, `is_image` and every
stream (cover art flagged as `attached_pic`).

## Analysis (`fanout_media::analysis`)

| Function | Result |
|---|---|
| `analyze(&ff, path, AnalyzeOptions, progress, cancel)` | `Analysis` with all of the below (each part can be switched off) |
| `detect_silence(&ff, path, SilenceOptions { noise_db, min_duration_ms }, duration_ms, cancel)` | `Vec<Interval { start_ms, end_ms }>` |
| `measure_loudness(&ff, path, cancel)` | `Loudness { integrated_lufs, true_peak_dbtp, lra, threshold_lufs, offset }` |
| `decode_mono(&ff, path, sample_rate, range, cancel)` | `Pcm` (mono f32) for the pure analysers |
| `energy_envelope(&pcm, hop_ms)` | `EnergyEnvelope { hop_ms, rms_db, normalized }` (+ `at`, `mean`) |
| `analyze_beats(&pcm)` | `BeatAnalysis { bpm, confidence, beats_ms, downbeats_ms, onsets_ms }` |
| `detect_scenes(&ff, path, threshold, cancel)` | `Vec<SceneChange { at_ms, score }>` (scdet, 0–100) |
| `extract_frame(&ff, path, at_ms, ImageFormat::Jpeg/Png, max_width, cancel)` | encoded image bytes |
| `sharpness_at(&ff, path, at_ms, cancel)` / `laplacian_variance(gray, w, h)` | variance of the Laplacian on a 320 px grey frame (higher = sharper; < 50 blurry, > 300 crisp) |
| `interesting_moments(duration_ms, energy, scenes, onsets, MomentOptions)` | best non-overlapping windows, `score` 0–1 |

The beat tracker uses spectral-flux onsets, autocorrelation tempo with a 120 BPM log-Gaussian prior, an
Ellis-style dynamic-programming tracker, and picks the 4/4 downbeat phase with the strongest onsets.
`confidence < ~0.3` means "no clear pulse"; below 0.05 no beats are returned.

## Project model

`fanout_media::project::Project` (JSON: snake_case, `version: 1`), mirrored in
`apps/studio/src/lib/project.ts`. Key rules:

- Clip `in_ms/out_ms` and crop/zoom keyframe `at_ms` are **source** times. Overlay, audio-track, subtitle
  and marker times are relative to the start of the **main timeline** (first clip). Intro/outro are joined
  around the finished main part with hard cuts and get no overlays, music, subtitles or watermark.
- Rects, crops and zoom centres are normalised (0..1). Crop windows must keep a constant size; zoom
  (`scale` 1..5) produces punch-ins (`easing: hold`) or smooth zooms.
- `MediaSource` is `{kind: "path", path}` | `{kind: "asset", id}` | `{kind: "media", id}`. Only local
  paths render; call `project.resolve_sources(|s| …)` first.
- Paths must be plain local files. The validator rejects URL/protocol prefixes (`http:`, `concat:`,
  `file:` …), a leading `-`, control characters, and UNC shares or device paths (`\\server\share`,
  `//server`, `\\?\`, `\\.\`, `\??\`). UNC and device paths are rejected because opening them on Windows
  can leak NTLM credentials or reach other hosts. ffmpeg also runs with `-protocol_whitelist file` and
  `file:` inputs, so projects from other users or agents cannot reach any other protocol.

### Source policy: which mode to use

`RenderOptions::policy` (a `fanout_media::SourcePolicy`) decides which folders a project may read from.
`Project::check_policy(&policy)` runs the same check on its own, for example before analysing a project's
files.

| Where the project comes from | Policy |
|---|---|
| A local project the user opened or created in the Studio, or a CLI call by the user on their own files | `SourcePolicy::trusted()` (the default) |
| Loaded from the Hub (`posts.project`, possibly edited by teammates), or created or changed by an agent through MCP/CLI | `SourcePolicy::restricted([user-selected media folders…, <Fanout cache dir>])` |

In restricted mode every path is canonicalised, which resolves `..` and symlinks. It must be an
existing file inside one of the roots. This covers clip, intro/outro, overlay, audio, watermark and
font paths, plus the ASS and default-font paths in `RenderOptions`. Violations return
`MediaError::InvalidProject` with code `unsafe_path`. The `reason` is `outside_allowed_roots` or
`not_found`; the other reasons are `scheme`, `leading_dash`, `control_character` and
`network_or_device`. Asset and media ids are resolved by the caller (`Project::resolve_sources`) to
downloaded files in the Fanout cache dir, which is one of the roots. Analysis functions take plain paths,
so check those paths with `policy.check(path)` before analysing them.
- `project.validate() -> Result<(), Vec<ValidationError>>`; each error is `{ path: "video[2].crop[0]",
  code: "invalid_crop", …details }`. The renderer adds `outside_source` after probing.
- `project.derive()` recomputes `duration_ms`; `timeline_ms()` gives the main timeline length.

## Rendering

```rust
use fanout_media::{render, render_preview, Preset, RenderOptions};

let mut opts = RenderOptions::new("out/shorts.mp4", Preset::Shorts);
opts.subtitles_ass = Some(ass_path); // burned in when project.subtitles.burn_in; fonts next to the ASS file are found (fontsdir)
let report = render(&ff, &project, &opts, Some(progress), Some(&cancel)).await?;
// report: output, preset, duration_ms, width, height, measured_loudness, warnings
let preview = render_preview(&ff, &project, "preview.mp4", None, None, Some(&cancel)).await?;
```

| Preset | Output | Video | Audio | Limit (warning) |
|---|---|---|---|---|
| `youtube` | canvas size | H.264 High, YouTube SDR bitrate by resolution/fps (1080p 8/12 Mbit/s …), GOP fps/2 | AAC 320k | 12 h |
| `shorts` | 1080×1920 (letterboxed if needed), ≤ 60 fps | H.264 8/12 Mbit/s | AAC 256k | 3 min |
| `reels` | 1080×1920, ≤ 60 fps | H.264 8 Mbit/s | AAC 256k | 15 min |
| `tiktok` | 1080×1920, ≤ 60 fps | H.264 10 Mbit/s | AAC 256k | 10 min |
| `master` | canvas size | H.264 CRF 16 slow | AAC 320k | – |
| `preview` | longest side 640, ≤ 30 fps | ultrafast CRF 30 | AAC 96k, one-pass loudnorm | – |

Pipeline: validate → probe all sources → (two-pass presets) measure the final mix with `loudnorm`
(stage `measure`, first 20 % of progress) → encode with `linear=true` normalisation to
`audio_fx.loudness_lufs` (default −14 LUFS, `null` = off). The graph covers trim + speed (`setpts`/`atempo`),
cuts (`concat`) and crossfades (`xfade` + `acrossfade`), reframe crop (per-frame interpolated `crop`
expressions), zoom (`zoompan` on a 2× upscaled frame), overlays (image fit, video/B-roll cover with an optional Ken Burns move for still images (`ken_burns`), text via
`drawtext` from a text file – no escaping issues) with time windows and fades, ASS burn-in (`subtitles`),
watermark, music/SFX tracks with gain and fades, ducking (`sidechaincompress` keyed by clip audio + `voice`
tracks), `afftdn` denoise and a light dereverb approximation (high-pass + downward expander).
The filter graph is written to a script file in the work dir (`-/filter_complex`, or
`-filter_complex_script` for ffmpeg 6).

For tests or a "show command" debug view, `render::build_plan(&project, &facts, &GraphOptions)` returns the
inputs and filter graph without running ffmpeg (`render::collect_facts` probes the sources).

## Tests

`cargo test -p fanout-media` runs unit tests (validation, filter graph strings, beat tracker on synthetic
click tracks, sharpness, parsers) and integration tests that generate fixtures with lavfi. Integration tests
skip when no ffmpeg is found; point them at one with `FANOUT_FFMPEG=<binary or dir>` or
`FANOUT_MEDIA_DATA_DIR=<dir with bin/>`. `FANOUT_MEDIA_TEST_DOWNLOAD=1` (with `FANOUT_MEDIA_DATA_DIR`) also
runs the real pinned download.
