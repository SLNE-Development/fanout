//! Tauri commands for `crates/transcribe`: whisper model management, transcription of a media file and
//! subtitle export (SRT, WebVTT, ASS). Transcription runs on the blocking pool and reports
//! `engine-progress` events (`decode`, `load`, `transcribe`); `engine_cancel(job_id)` aborts it.

use std::path::Path;
use std::sync::Arc;

use fanout_transcribe::{
    CueOptions, CutOptions, CutSuggestion, Language, ModelStatus, SubtitleStyle, TranscribeError, TranscribeOptions, Transcriber, Transcript,
    WhisperModel, decode_with_ffmpeg, download_model, list_models, suggest_cuts, to_ass, to_srt, to_vtt, transcribe_blocking,
};
use serde::Deserialize;
use tauri::{AppHandle, State};

use crate::engine::{self, EngineState, PathGate, Reporter, Trust, hash_key};
use crate::error::{AppError, AppResult};
use crate::media::ffmpeg;

pub fn transcribe_error(err: TranscribeError) -> AppError {
    let code = match &err {
        TranscribeError::ModelMissing(_) => "model_missing",
        TranscribeError::UnknownModel(_) => "unknown_model",
        TranscribeError::ModelLoad { .. } => "model_load_failed",
        TranscribeError::Download(_) => "download_failed",
        TranscribeError::ChecksumMismatch { .. } => "checksum_mismatch",
        TranscribeError::FfmpegMissing { .. } => "ffmpeg_not_found",
        TranscribeError::Decode(_) => "decode_failed",
        TranscribeError::NoAudio => "no_audio_stream",
        TranscribeError::Whisper(_) => "transcribe_failed",
        TranscribeError::Cancelled => "canceled",
        TranscribeError::Io(_) => "io_error",
    };
    AppError::new(code, err.to_string()).with_detail(format!("{err:?}"))
}

fn model(id: &str) -> AppResult<WhisperModel> {
    WhisperModel::from_id(id).map_err(transcribe_error)
}

#[tauri::command]
pub fn whisper_models(app: AppHandle) -> AppResult<Vec<ModelStatus>> {
    Ok(list_models(&engine::models_dir(&app)?))
}

/// Downloads a model (resumable, SHA-256 verified) with `engine-progress` events (stage `download`).
#[tauri::command]
pub async fn whisper_download(app: AppHandle, state: State<'_, EngineState>, job_id: String, model_id: String) -> AppResult<Vec<ModelStatus>> {
    let m = model(&model_id)?;
    let dir = engine::models_dir(&app)?;
    let job = state.job(&job_id);
    let reporter = Reporter::new(&app, &job_id);
    download_model(
        m,
        &dir,
        |p| reporter.emit("download", if p.total > 0 { p.downloaded as f64 / p.total as f64 } else { 0.0 }, Some(p.downloaded), Some(p.total)),
        Some(&job.handle.whisper),
    )
    .await
    .map_err(transcribe_error)?;
    Ok(list_models(&dir))
}

#[tauri::command]
pub async fn whisper_delete(app: AppHandle, state: State<'_, EngineState>, model_id: String) -> AppResult<Vec<ModelStatus>> {
    let m = model(&model_id)?;
    let dir = engine::models_dir(&app)?;
    let path = m.path_in(&dir);
    {
        let mut loaded = state.transcriber.lock().await;
        if loaded.as_ref().is_some_and(|(p, _)| p == &path) {
            *loaded = None;
        }
    }
    for file in [path.clone(), path.with_extension("bin.part")] {
        if tokio::fs::try_exists(&file).await.unwrap_or(false) {
            tokio::fs::remove_file(&file).await?;
        }
    }
    Ok(list_models(&dir))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct TranscribeRequest {
    /// Model id; default from the settings.
    model: Option<String>,
    /// ISO 639-1 or `auto`; default from the settings.
    language: Option<String>,
    /// Names and terms that help spelling.
    initial_prompt: Option<String>,
}

async fn transcriber(state: &EngineState, path: std::path::PathBuf) -> AppResult<Arc<Transcriber>> {
    let mut loaded = state.transcriber.lock().await;
    if let Some((p, t)) = loaded.as_ref()
        && p == &path
    {
        return Ok(t.clone());
    }
    let load_path = path.clone();
    let t = tokio::task::spawn_blocking(move || Transcriber::load(&load_path))
        .await
        .map_err(|e| AppError::new("internal", "Das Sprachmodell konnte nicht geladen werden.").with_detail(e.to_string()))?
        .map_err(transcribe_error)?;
    let t = Arc::new(t);
    *loaded = Some((path, t.clone()));
    Ok(t)
}

/// Transcribes the audio of a local media file with word timestamps.
#[tauri::command]
pub async fn transcribe_media(
    app: AppHandle,
    state: State<'_, EngineState>,
    job_id: String,
    path: String,
    trust: Option<Trust>,
    request: Option<TranscribeRequest>,
) -> AppResult<Transcript> {
    PathGate::new(&app, &state, trust.unwrap_or_default())?.check(&path)?;
    let request = request.unwrap_or_default();
    let settings = state.settings(&app);
    let m = model(request.model.as_deref().unwrap_or(&settings.whisper_model))?;
    let model_path = m.path_in(&engine::models_dir(&app)?);
    if !model_path.is_file() {
        return Err(transcribe_error(TranscribeError::ModelMissing(m.id().to_owned())));
    }
    let lang = request.language.unwrap_or(settings.whisper_language).to_ascii_lowercase();
    let language = if lang == "auto" { Language::Auto } else { Language::Code(lang) };

    let ff = ffmpeg(&app, &state).await?;
    let job = state.job(&job_id);
    let reporter = Reporter::new(&app, &job_id);
    reporter.emit("decode", 0.0, None, None);
    let pcm = decode_with_ffmpeg(&ff.ffmpeg, Path::new(&path), Some(&job.handle.whisper)).await.map_err(transcribe_error)?;
    reporter.emit("load", 0.05, None, None);
    let t = transcriber(&state, model_path).await?;
    if job.handle.whisper.is_cancelled() {
        return Err(transcribe_error(TranscribeError::Cancelled));
    }
    let progress_reporter = reporter.clone();
    let opts = TranscribeOptions { language, initial_prompt: request.initial_prompt.filter(|p| !p.trim().is_empty()), ..Default::default() };
    let transcript = transcribe_blocking(
        t,
        pcm,
        opts,
        Some(Box::new(move |pct| progress_reporter.emit("transcribe", 0.05 + 0.95 * f64::from(pct) / 100.0, None, None))),
        Some(job.handle.whisper.clone()),
    )
    .await
    .map_err(transcribe_error)?;
    reporter.emit("transcribe", 1.0, None, None);
    Ok(transcript)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleFormat {
    Srt,
    Vtt,
    Ass,
}

impl SubtitleFormat {
    fn ext(self) -> &'static str {
        match self {
            SubtitleFormat::Srt => "srt",
            SubtitleFormat::Vtt => "vtt",
            SubtitleFormat::Ass => "ass",
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    /// Style for ASS (burn-in); SRT/VTT use its line limits when no `cues` options are given.
    style: Option<SubtitleStyle>,
    cues: Option<CueOptions>,
    /// Script resolution for ASS (the canvas size).
    width: Option<u32>,
    height: Option<u32>,
    /// Font file (`.ttf`/`.otf`) for ASS: its family name replaces `style.font_family` and the file is
    /// copied next to the ASS file so the renderer finds it (`fontsdir`).
    font_file: Option<String>,
}

fn export(transcript: &Transcript, format: SubtitleFormat, opts: &ExportOptions) -> String {
    let style = opts.style.clone().unwrap_or_default();
    let cues = opts.cues.unwrap_or_else(|| if opts.style.is_some() { style.cue_options() } else { CueOptions::default() });
    match format {
        SubtitleFormat::Srt => to_srt(transcript, &cues),
        SubtitleFormat::Vtt => to_vtt(transcript, &cues),
        SubtitleFormat::Ass => to_ass(transcript, &style, opts.width.unwrap_or(1080), opts.height.unwrap_or(1920)),
    }
}

/// Subtitle text in the given format.
#[tauri::command]
pub fn transcript_export(transcript: Transcript, format: SubtitleFormat, options: Option<ExportOptions>) -> String {
    export(&transcript, format, &options.unwrap_or_default())
}

/// A font file the subtitles may use: `.ttf`/`.otf`/`.ttc`, readable under the source policy.
fn check_font(gate: &PathGate, path: &str) -> AppResult<()> {
    gate.check(path)?;
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if !matches!(ext.as_str(), "ttf" | "otf" | "ttc") {
        return Err(AppError::invalid("Das ist keine Schriftdatei (.ttf oder .otf)."));
    }
    Ok(())
}

async fn read_font(path: &str) -> AppResult<(Vec<u8>, String)> {
    let bytes = tokio::fs::read(path).await?;
    let family = font_family(&bytes).ok_or_else(|| AppError::invalid("Die Schriftdatei konnte nicht gelesen werden."))?;
    Ok((bytes, family))
}

/// Writes the subtitle file into the cache (`<cache>/media/subtitles`) and returns its path – for burn-in
/// (`media_render`'s `subtitles_ass`) or uploading as a caption file. With `font_file` the ASS file lands in
/// its own folder together with a copy of the font.
#[tauri::command]
pub async fn transcript_export_file(
    app: AppHandle,
    state: State<'_, EngineState>,
    transcript: Transcript,
    format: SubtitleFormat,
    options: Option<ExportOptions>,
    trust: Option<Trust>,
) -> AppResult<String> {
    let mut options = options.unwrap_or_default();
    let font = match options.font_file.take().filter(|_| format == SubtitleFormat::Ass) {
        Some(path) => {
            check_font(&PathGate::new(&app, &state, trust.unwrap_or_default())?, &path)?;
            let (bytes, family) = read_font(&path).await?;
            let ext = Path::new(&path).extension().and_then(|e| e.to_str()).unwrap_or("ttf").to_ascii_lowercase();
            let mut style = options.style.clone().unwrap_or_default();
            style.font_family = family;
            options.style = Some(style);
            Some((bytes, ext))
        }
        None => None,
    };
    let text = export(&transcript, format, &options);
    let dir = engine::media_cache(&app, "subtitles")?;
    let target = match font {
        None => dir.join(format!("{}.{}", hash_key(&[text.as_bytes()]), format.ext())),
        Some((bytes, ext)) => {
            let folder = dir.join(hash_key(&[text.as_bytes(), &bytes]));
            tokio::fs::create_dir_all(&folder).await?;
            tokio::fs::write(folder.join(format!("font.{ext}")), &bytes).await?;
            folder.join(format!("subtitles.{}", format.ext()))
        }
    };
    tokio::fs::write(&target, text).await?;
    Ok(target.to_string_lossy().into_owned())
}

/// Family name of a font file (for the style editor and the ASS `Fontname`).
#[tauri::command]
pub async fn font_family_name(app: AppHandle, state: State<'_, EngineState>, path: String, trust: Option<Trust>) -> AppResult<String> {
    check_font(&PathGate::new(&app, &state, trust.unwrap_or_default())?, &path)?;
    Ok(read_font(&path).await?.1)
}

/// Reads the family name (name id 1, else 16) from a TrueType/OpenType file or the first font of a
/// collection. Prefers Windows English, then other Windows/Unicode names, then Macintosh Roman.
pub fn font_family(data: &[u8]) -> Option<String> {
    let u16_at = |o: usize| data.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let u32_at = |o: usize| data.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let base = if data.get(0..4)? == b"ttcf" { u32_at(12)? as usize } else { 0 };
    let tables = u16_at(base + 4)? as usize;
    let name = (0..tables).find_map(|i| {
        let rec = base + 12 + i * 16;
        if data.get(rec..rec + 4)? == b"name" { u32_at(rec + 8).map(|o| o as usize) } else { None }
    })?;
    let count = u16_at(name + 2)? as usize;
    let strings = name + u16_at(name + 4)? as usize;
    let mut best: Option<(u8, String)> = None;
    for i in 0..count.min(4096) {
        let rec = name + 6 + i * 12;
        let (platform, encoding, language, name_id) = (u16_at(rec)?, u16_at(rec + 2)?, u16_at(rec + 4)?, u16_at(rec + 6)?);
        let (len, off) = (u16_at(rec + 8)? as usize, u16_at(rec + 10)? as usize);
        if name_id != 1 && name_id != 16 {
            continue;
        }
        let Some(raw) = data.get(strings + off..strings + off + len) else { continue };
        let (rank, text) = match platform {
            0 | 3 => {
                let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
                (if platform == 3 && language == 0x409 { 0 } else { 2 }, String::from_utf16_lossy(&units))
            }
            1 if encoding == 0 => (4, raw.iter().map(|&b| if b.is_ascii() { b as char } else { '?' }).collect()),
            _ => continue,
        };
        // The legacy family (1) beats the typographic family (16): libass matches the former.
        let rank = rank + u8::from(name_id == 16);
        let text = text.trim().to_owned();
        if !text.is_empty() && best.as_ref().is_none_or(|(r, _)| rank < *r) {
            best = Some((rank, text));
        }
    }
    best.map(|(_, t)| t)
}

/// Filler words and long pauses as cut suggestions (the editor turns them into markers).
#[tauri::command]
pub fn transcript_cut_suggestions(transcript: Transcript, options: Option<CutOptions>) -> Vec<CutSuggestion> {
    suggest_cuts(&transcript, &options.unwrap_or_default())
}

/// Saves text (exported subtitles) to a file the user chose in a save dialog.
#[tauri::command]
pub async fn write_text_file(path: String, contents: String) -> AppResult<()> {
    let p = Path::new(&path);
    let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if !p.is_absolute() || !matches!(ext.as_str(), "srt" | "vtt" | "ass" | "txt" | "json") {
        return Err(AppError::invalid("Ungültiger Zielpfad."));
    }
    fanout_media::paths::check_local_path(&path).map_err(|_| AppError::invalid("Ungültiger Zielpfad."))?;
    tokio::fs::write(p, contents).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fanout_transcribe::{Segment, Word};

    fn transcript() -> Transcript {
        let w = |s, e, t: &str| Word { start_ms: s, end_ms: e, text: t.into(), prob: 0.9 };
        Transcript {
            language: "de".into(),
            segments: vec![Segment { start_ms: 0, end_ms: 1500, text: "Hallo ähm Welt".into(), words: vec![w(0, 400, "Hallo"), w(500, 800, "ähm"), w(900, 1500, "Welt")] }],
        }
    }

    #[test]
    fn exports_all_formats() {
        let t = transcript();
        assert!(export(&t, SubtitleFormat::Srt, &ExportOptions::default()).contains("00:00:00,000 -->"));
        assert!(export(&t, SubtitleFormat::Vtt, &ExportOptions::default()).starts_with("WEBVTT"));
        let ass = export(&t, SubtitleFormat::Ass, &ExportOptions { width: Some(1920), height: Some(1080), ..Default::default() });
        assert!(ass.contains("PlayResX: 1920"));
    }

    /// The style the editor sends (`toAssStyle` in panels/subtitles/style.ts) deserialises, box included.
    #[test]
    fn accepts_the_editor_style() {
        let opts: ExportOptions = serde_json::from_value(serde_json::json!({
            "style": { "font_family": "Arial Black", "font_size": 96, "bold": true, "primary_color": "#FFFFFF", "highlight_color": "#FFD400",
                       "outline_color": "#000000", "back_color": "#000000A0", "outline_width": 6, "shadow": 3, "position": "center",
                       "margin": 576, "margin_h": 60, "max_chars_per_line": 16, "max_lines": 2, "uppercase": true, "karaoke": "word_pop",
                       "background_box": true },
            "width": 1080, "height": 1920, "font_file": null
        }))
        .unwrap();
        let ass = export(&transcript(), SubtitleFormat::Ass, &opts);
        assert!(ass.contains(",0,0,3,6,3,5,60,60,0,1\n"), "{ass}");
        assert!(ass.contains("\\fscx120"), "{ass}");
    }

    fn system_font() -> Option<std::path::PathBuf> {
        let windir = std::env::var_os("WINDIR").map(std::path::PathBuf::from)?;
        let p = windir.join("Fonts").join("arial.ttf");
        p.is_file().then_some(p)
    }

    #[test]
    fn reads_an_installed_font() {
        let Some(path) = system_font() else {
            eprintln!("skipping: no arial.ttf");
            return;
        };
        assert_eq!(font_family(&std::fs::read(path).unwrap()).as_deref(), Some("Arial"));
    }

    /// With a real ffmpeg (`FANOUT_FFMPEG`, skipped otherwise): word-pop subtitles in a box, with the font file
    /// shipped next to the ASS file (`fontsdir`), burn into a render without warnings.
    #[tokio::test]
    async fn burns_styled_subtitles_with_ffmpeg() {
        use fanout_media::{Ffmpeg, LocateOptions, Preset, RenderOptions};
        let opts = LocateOptions { configured: std::env::var_os("FANOUT_FFMPEG").map(std::path::PathBuf::from), data_dir: None };
        let Ok(ff) = Ffmpeg::locate(&opts).await else {
            eprintln!("skipping: no ffmpeg");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.mp4");
        let status = std::process::Command::new(&ff.ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=540x960:rate=30:duration=2", "-f", "lavfi", "-i", "sine=duration=2", "-shortest", "-pix_fmt", "yuv420p"])
            .arg(&clip)
            .status()
            .unwrap();
        assert!(status.success());
        let style = SubtitleStyle { karaoke: fanout_transcribe::KaraokeMode::WordPop, background_box: true, ..Default::default() };
        let ass_dir = dir.path().join("subs");
        std::fs::create_dir_all(&ass_dir).unwrap();
        if let Some(font) = system_font() {
            std::fs::copy(font, ass_dir.join("font.ttf")).unwrap();
        }
        let ass = ass_dir.join("subtitles.ass");
        std::fs::write(&ass, export(&transcript(), SubtitleFormat::Ass, &ExportOptions { style: Some(style), width: Some(540), height: Some(960), ..Default::default() })).unwrap();
        let project: fanout_media::Project = serde_json::from_value(serde_json::json!({
            "version": 1, "canvas": { "width": 540, "height": 960, "fps": 30 },
            "video": [{ "source": { "kind": "path", "path": clip.to_string_lossy() }, "in_ms": 0, "out_ms": 2000 }],
            "subtitles": { "burn_in": true, "cues": [{ "start_ms": 0, "end_ms": 1500, "text": "Hallo ähm Welt" }] }
        }))
        .unwrap();
        let out = dir.path().join("out.mp4");
        let mut ro = RenderOptions::new(&out, Preset::Preview);
        ro.subtitles_ass = Some(ass);
        let report = fanout_media::render(&ff, &project, &ro, None, None).await.unwrap();
        assert!(report.warnings.iter().all(|w| !w.contains("subtitles")), "{:?}", report.warnings);
        assert!(out.is_file());
    }

    #[test]
    fn finds_filler_words() {
        let cuts = transcript_cut_suggestions(transcript(), None);
        assert!(!cuts.is_empty());
    }

    /// Minimal sfnt with only a `name` table holding (platform, language, name id, bytes) records.
    fn font_with_names(names: &[(u16, u16, u16, Vec<u8>)]) -> Vec<u8> {
        let count = names.len() as u16;
        let mut name = Vec::new();
        for v in [0u16, count, 6 + 12 * count] {
            name.extend_from_slice(&v.to_be_bytes());
        }
        let mut strings = Vec::new();
        for (platform, language, id, bytes) in names {
            let encoding: u16 = if *platform == 3 { 1 } else { 0 };
            for v in [*platform, encoding, *language, *id, bytes.len() as u16, strings.len() as u16] {
                name.extend_from_slice(&v.to_be_bytes());
            }
            strings.extend_from_slice(bytes);
        }
        name.extend_from_slice(&strings);
        let mut font = vec![0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        font.extend_from_slice(b"name");
        font.extend_from_slice(&0u32.to_be_bytes());
        font.extend_from_slice(&28u32.to_be_bytes());
        font.extend_from_slice(&(name.len() as u32).to_be_bytes());
        font.extend_from_slice(&name);
        font
    }

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_be_bytes).collect()
    }

    #[test]
    fn reads_font_family_names() {
        let font = font_with_names(&[
            (1, 0, 1, b"Mac Name".to_vec()),
            (3, 0x407, 1, utf16("Deutsch")),
            (3, 0x409, 16, utf16("Brand")),
            (3, 0x409, 1, utf16("Brand Black")),
        ]);
        assert_eq!(font_family(&font).as_deref(), Some("Brand Black"));
        assert_eq!(font_family(&font_with_names(&[(1, 0, 1, b"Mac Name".to_vec())])).as_deref(), Some("Mac Name"));
        assert_eq!(font_family(b"not a font"), None);
        assert_eq!(font_family(&font[..20]), None);

        // Collection: header, then the first font; its table offsets are absolute.
        let inner = font_with_names(&[(3, 0x409, 1, utf16("In Collection"))]);
        let mut ttc = b"ttcf".to_vec();
        ttc.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 16]);
        ttc.extend_from_slice(&inner);
        ttc[16 + 20..16 + 24].copy_from_slice(&(16u32 + 28).to_be_bytes());
        assert_eq!(font_family(&ttc).as_deref(), Some("In Collection"));
    }

    #[test]
    fn rejects_non_font_files() {
        let gate = PathGate::from_parts(fanout_media::SourcePolicy::trusted(), Default::default());
        let dir = std::env::temp_dir();
        let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
        assert!(check_font(&gate, &path("brand.ttf")).is_ok());
        assert!(check_font(&gate, &path("Brand.OTF")).is_ok());
        assert_eq!(check_font(&gate, &path("evil.exe")).unwrap_err().code, "invalid_input");
    }

    #[test]
    fn maps_errors() {
        assert_eq!(transcribe_error(TranscribeError::Cancelled).code, "canceled");
        assert_eq!(transcribe_error(TranscribeError::ModelMissing("small".into())).code, "model_missing");
    }
}
