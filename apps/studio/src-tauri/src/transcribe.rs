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

/// Writes the subtitle file into the cache (`<cache>/media/subtitles`) and returns its path – for burn-in
/// (`media_render`'s `subtitles_ass`) or uploading as a caption file.
#[tauri::command]
pub async fn transcript_export_file(app: AppHandle, transcript: Transcript, format: SubtitleFormat, options: Option<ExportOptions>) -> AppResult<String> {
    let text = export(&transcript, format, &options.unwrap_or_default());
    let key = hash_key(&[text.as_bytes()]);
    let target = engine::media_cache(&app, "subtitles")?.join(format!("{key}.{}", format.ext()));
    tokio::fs::write(&target, text).await?;
    Ok(target.to_string_lossy().into_owned())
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

    #[test]
    fn finds_filler_words() {
        let cuts = transcript_cut_suggestions(transcript(), None);
        assert!(!cuts.is_empty());
    }

    #[test]
    fn maps_errors() {
        assert_eq!(transcribe_error(TranscribeError::Cancelled).code, "canceled");
        assert_eq!(transcribe_error(TranscribeError::ModelMissing("small".into())).code, "model_missing");
    }
}
