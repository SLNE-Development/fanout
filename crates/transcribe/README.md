# fanout-transcribe

Local speech-to-text for Fanout (Studio + CLI) on top of [whisper.cpp](https://github.com/ggml-org/whisper.cpp)
via `whisper-rs` 0.16. No cloud, no API key: the only network access is the one-time model download from
Hugging Face.

## Build requirements

whisper.cpp is compiled from source by `whisper-rs-sys`:

* **cmake** and a C/C++ toolchain (MSVC on Windows, gcc/clang on Linux, Xcode CLT on macOS).
* **libclang** for bindgen (the bundled bindings in `whisper-rs-sys` are Linux-only, so they are not used).
  GitHub runners already have it. On Windows install LLVM (`winget install LLVM.LLVM`) or point
  `LIBCLANG_PATH` at a directory containing `libclang.dll`.
* CMake installed per user via winget lives in `%LOCALAPPDATA%\Microsoft\WinGet\Links`; add that to `PATH`.

GPU backends are off by default; opt in with the crate features `cuda`, `vulkan`, `metal` or `hipblas`.

## API

```rust
use fanout_transcribe::*;

// 1. Models (store in <data>/models)
let models: Vec<ModelStatus> = list_models(&models_dir);          // id, label, hint, size, sha256, url, downloaded
let path = download_model(WhisperModel::Small, &models_dir,
    |p: DownloadProgress| emit(p.downloaded, p.total), Some(&cancel)).await?;

// 2. Audio → 16 kHz mono f32
let pcm = decode_with_ffmpeg(&ffmpeg_path, &media_path, Some(&cancel)).await?;   // any media file
let pcm = pcm_from_wav(&bytes)?;                                                 // 16 kHz WAV, no ffmpeg

// 3. Transcribe (load once, reuse; CPU heavy → blocking pool)
let t = Arc::new(Transcriber::load(&path)?);
let opts = TranscribeOptions { language: Language::Auto, ..Default::default() };  // default: German
let transcript = transcribe_blocking(t, pcm, opts, Some(Box::new(|pct| ...)), Some(cancel)).await?;

// 4. Export
let srt = to_srt(&transcript, &CueOptions::default());
let vtt = to_vtt(&transcript, &CueOptions::default());
let ass = to_ass(&transcript, &SubtitleStyle { karaoke: KaraokeMode::WordPop, ..Default::default() }, 1080, 1920);

// 5. Cut suggestions (filler words + pauses)
let cuts: Vec<CutSuggestion> = suggest_cuts(&transcript, &CutOptions::default());
```

`CancelToken` is a cloneable flag; `cancel.cancel()` aborts whisper inference (abort callback), the ffmpeg
decode and the model download (the `.part` file is kept, the next call resumes with an HTTP `Range`).

### Data model (serde, snake_case – mirror it in TypeScript)

```text
Transcript { language: "de", segments: [Segment] }
Segment    { start_ms, end_ms, text, words: [Word] }
Word       { start_ms, end_ms, text, prob }          // text keeps punctuation ("Hallo,")
```

Words are merged from whisper token timestamps (a token with a leading space starts a word; UTF-8 bytes
split across tokens are joined, punctuation does not stretch the word). Timestamps are clamped to the
segment and monotonic.

### Models

Pinned to Hugging Face revision `5359861c739e955e79d9a303bcbc70fb988958b1` of `ggerganov/whisper.cpp`:

| id               | file                      | size         | SHA-256 |
|------------------|---------------------------|--------------|---------|
| `base`           | `ggml-base.bin`           | 147,951,465  | `60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe` |
| `small`          | `ggml-small.bin`          | 487,601,967  | `1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b` |
| `medium`         | `ggml-medium.bin`         | 1,533,763,059| `6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208` |
| `large-v3-turbo` | `ggml-large-v3-turbo.bin` | 1,624,555,275| `1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69` |

URL: `https://huggingface.co/ggerganov/whisper.cpp/resolve/<revision>/<file>`.

### Subtitle styles

`SubtitleStyle` (serde, all fields optional with defaults): `font_family`, `font_size` (px of the script
resolution), `bold`, `primary_color` / `highlight_color` / `outline_color` / `back_color` (`"#RRGGBB"` or
`"#RRGGBBAA"`), `outline_width`, `shadow`, `position` (`bottom` | `center` | `top`), `margin`, `margin_h`,
`max_chars_per_line`, `max_lines`, `uppercase`, `background_box` (opaque box in `back_color` behind each line,
`outline_width` is the padding), `karaoke`:

| `karaoke`        | ASS output |
|------------------|------------|
| `none`           | one event per cue |
| `karaoke`        | one event per cue with `\k` timings (spoken words fill with the highlight colour) |
| `word_highlight` | one event per word; only the current word is highlighted |
| `word_pop`       | like `word_highlight`, the current word scales up briefly (`\fscx`/`\t`) |

`build_cues` exposes the line/cue grouping (segment ends, gaps > 1.2 s and cues > 7 s always split) for UI
previews.

### Cut suggestions

`suggest_cuts` returns sorted, non-overlapping `CutSuggestion { start_ms, end_ms, kind }`, where `kind` is
`{"kind":"filler","word":"ähm","confidence":"high"|"low"}` or `{"kind":"pause","gap_ms":1200}`.

* Hesitation sounds (`äh`, `ähm`, `öhm`, `hm` …; English `uh`, `um`, `erm` …) are `high`. Repeated letters
  are collapsed (`äääähmmm`). Language-aware: German `um` is a preposition and never flagged.
* Soft fillers (`also`, `halt`, `quasi`, `sozusagen`; `like`, `basically` …) are `low` and only reported when
  set off by a comma or a pause ≥ 250 ms – the UI should ask before cutting those.
* Pauses: gaps between words above `pause_threshold_ms` (700); `pause_keep_ms` (150) of silence is kept on
  each side.

## Tests

```sh
cargo test -p fanout-transcribe                     # unit tests (no model needed)
FANOUT_WHISPER_MODEL=/path/ggml-base.bin FANOUT_WHISPER_WAV=speech16k.wav FANOUT_WHISPER_EXPECT=willkommen \
  cargo test -p fanout-transcribe --release --test model_integration -- --nocapture
cargo run -p fanout-transcribe --release --example transcribe -- <models-dir> base <media> [ffmpeg]
```

The integration tests skip themselves when `FANOUT_WHISPER_MODEL` is not set.
