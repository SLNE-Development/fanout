//! Tauri commands for `crates/media`: ffmpeg status and download, probing, analysis, thumbnails and
//! rendering (exact platform renders and the fast editor preview). Everything long-running reports
//! `engine-progress` events and can be cancelled with `engine_cancel(job_id)`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fanout_media::analysis::{self, Analysis, AnalyzeOptions, ImageFormat};
use fanout_media::ffmpeg::{FfmpegOrigin, pinned_build, current_platform};
use fanout_media::project::{ValidationError, ValidationErrorKind};
use fanout_media::{Ffmpeg, LocateOptions, MediaError, MediaInfo, Preset, Progress, ProgressFn, Project, RenderOptions, RenderReport, SourcePolicy};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, State};

use crate::engine::{self, EngineState, PathGate, Reporter, Trust, file_identity, hash_key};
use crate::error::{AppError, AppResult};

// ---------------------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------------------

fn validation_message(errors: &[ValidationError]) -> String {
    let unsafe_path = errors.iter().any(|e| matches!(e.kind, ValidationErrorKind::UnsafePath { .. }));
    if unsafe_path {
        return "Das Projekt verweist auf Dateien, die nicht verwendet werden dürfen. Ordner in den Einstellungen unter „Medien & lokale KI“ freigeben.".into();
    }
    let first = errors.first().map(|e| &e.kind);
    match first {
        Some(ValidationErrorKind::EmptyTimeline) => "Die Zeitleiste ist leer – mindestens einen Clip hinzufügen.".into(),
        Some(ValidationErrorKind::InvalidRange { .. }) => "Ein Clip hat ein ungültiges Ende (Ende vor Anfang).".into(),
        Some(ValidationErrorKind::OutsideSource { .. }) => "Ein Clip reicht über das Ende seiner Datei hinaus.".into(),
        Some(ValidationErrorKind::TransitionTooLong { .. }) => "Eine Überblendung ist länger als der Clip.".into(),
        Some(ValidationErrorKind::FadesTooLong) => "Ein- und Ausblendung sind zusammen länger als die Musik.".into(),
        Some(ValidationErrorKind::OutsideTimeline { .. }) => "Ein Element liegt hinter dem Ende des Videos.".into(),
        Some(ValidationErrorKind::MissingSource) => "Einem Element fehlt die Datei.".into(),
        Some(ValidationErrorKind::InvalidLoudness { .. }) => "Die Ziel-Lautstärke liegt außerhalb des erlaubten Bereichs.".into(),
        _ => "Das Projekt enthält ungültige Angaben.".into(),
    }
}

/// German UI message for a media engine error; the technical text goes into `detail`.
pub fn media_error(err: MediaError) -> AppError {
    let detail = err.to_string();
    let message = match &err {
        MediaError::FfmpegNotFound { .. } => "Das Video-Werkzeug fehlt noch. In den Einstellungen unter „Medien & lokale KI“ herunterladen.".to_owned(),
        MediaError::FfmpegTooOld { found, required } => format!("Das installierte Video-Werkzeug ist zu alt ({found}, nötig ist {required}). Bitte in den Einstellungen die mitgelieferte Version herunterladen."),
        MediaError::UnsupportedPlatform { .. } => "Für dieses System gibt es keinen automatischen Download. Bitte ffmpeg installieren und den Pfad in den Einstellungen angeben.".to_owned(),
        MediaError::Download(_) => "Der Download ist fehlgeschlagen. Internetverbindung prüfen und erneut versuchen.".to_owned(),
        MediaError::ChecksumMismatch { .. } => "Die heruntergeladene Datei ist beschädigt. Bitte erneut versuchen.".to_owned(),
        MediaError::Archive(_) => "Die heruntergeladene Datei konnte nicht entpackt werden.".to_owned(),
        MediaError::ProcessFailed { .. } => "Die Videobearbeitung ist fehlgeschlagen. Ist die Datei beschädigt oder ein ungewöhnliches Format?".to_owned(),
        MediaError::Cancelled => "Abgebrochen.".to_owned(),
        MediaError::Parse { .. } => "Die Datei konnte nicht gelesen werden.".to_owned(),
        MediaError::InvalidProject(errors) => validation_message(errors),
        MediaError::UnresolvedSource(_) => "Eine Datei des Projekts ist noch nicht heruntergeladen.".to_owned(),
        MediaError::NoVideoStream(_) => "Die Datei enthält kein Bild.".to_owned(),
        MediaError::NoAudioStream(_) => "Die Datei enthält keinen Ton.".to_owned(),
        MediaError::Io(e) if e.kind() == std::io::ErrorKind::NotFound => "Die Datei wurde nicht gefunden.".to_owned(),
        MediaError::Io(_) => "Dateifehler beim Lesen oder Schreiben.".to_owned(),
    };
    let code = match err.code() {
        "cancelled" => "canceled",
        other => other,
    };
    let detail = match &err {
        MediaError::InvalidProject(errors) => serde_json::to_string(errors).unwrap_or(detail),
        _ => detail,
    };
    AppError::new(code, message).with_detail(detail)
}

// ---------------------------------------------------------------------------------------------------------
// ffmpeg
// ---------------------------------------------------------------------------------------------------------

fn locate_options(app: &AppHandle, state: &EngineState) -> AppResult<LocateOptions> {
    let settings = state.settings(app);
    Ok(LocateOptions { configured: settings.ffmpeg_path.map(PathBuf::from), data_dir: Some(engine::data_dir(app)?) })
}

/// Located ffmpeg (cached); never downloads.
pub async fn ffmpeg(app: &AppHandle, state: &EngineState) -> AppResult<Ffmpeg> {
    if let Some(ff) = state.cached_ffmpeg() {
        return Ok(ff);
    }
    let ff = Ffmpeg::locate(&locate_options(app, state)?).await.map_err(media_error)?;
    state.set_ffmpeg(Some(ff.clone()));
    Ok(ff)
}

#[derive(Serialize)]
pub struct FfmpegStatus {
    found: bool,
    version: Option<String>,
    origin: Option<FfmpegOrigin>,
    path: Option<String>,
    /// Why nothing usable was found (German message + code).
    problem: Option<AppError>,
    /// A pinned download exists for this platform.
    downloadable: bool,
}

fn status_of(result: Result<Ffmpeg, AppError>) -> FfmpegStatus {
    let downloadable = pinned_build(&current_platform()).is_some();
    match result {
        Ok(ff) => FfmpegStatus {
            found: true,
            version: Some(ff.version.raw.clone()),
            origin: Some(ff.origin),
            path: Some(ff.ffmpeg.to_string_lossy().into_owned()),
            problem: None,
            downloadable,
        },
        Err(e) => FfmpegStatus { found: false, version: None, origin: None, path: None, problem: Some(e), downloadable },
    }
}

#[tauri::command]
pub async fn ffmpeg_status(app: AppHandle, state: State<'_, EngineState>) -> AppResult<FfmpegStatus> {
    state.set_ffmpeg(None);
    Ok(status_of(ffmpeg(&app, &state).await))
}

/// Downloads the pinned ffmpeg build into the app data dir (if nothing usable is installed).
#[tauri::command]
pub async fn ffmpeg_download(app: AppHandle, state: State<'_, EngineState>, job_id: String) -> AppResult<FfmpegStatus> {
    let job = state.job(&job_id);
    let reporter = Reporter::new(&app, &job_id);
    let opts = locate_options(&app, &state)?;
    let ff = Ffmpeg::ensure(&opts, Some(progress_fn(&reporter)), Some(&job.handle.media)).await.map_err(media_error)?;
    state.set_ffmpeg(Some(ff.clone()));
    Ok(status_of(Ok(ff)))
}

fn progress_fn(reporter: &Arc<Reporter>) -> ProgressFn {
    let reporter = reporter.clone();
    Arc::new(move |p: Progress| {
        let stage = serde_json::to_value(p.stage).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        reporter.emit(&stage, p.fraction, p.done, p.total);
    })
}

// ---------------------------------------------------------------------------------------------------------
// Probe, analysis, frames
// ---------------------------------------------------------------------------------------------------------

#[tauri::command]
pub async fn media_probe(app: AppHandle, state: State<'_, EngineState>, path: String, trust: Option<Trust>) -> AppResult<MediaInfo> {
    PathGate::new(&app, &state, trust.unwrap_or_default())?.check(&path)?;
    let ff = ffmpeg(&app, &state).await?;
    fanout_media::probe(&ff, Path::new(&path), None).await.map_err(media_error)
}

/// Full analysis of one file (waveform envelope, beats, silences, scenes, loudness, moments). Results are
/// cached on disk per file version and options, so reopening the editor is instant.
#[tauri::command]
pub async fn media_analyze(
    app: AppHandle,
    state: State<'_, EngineState>,
    job_id: String,
    path: String,
    trust: Option<Trust>,
    options: Option<AnalyzeOptions>,
) -> AppResult<Analysis> {
    PathGate::new(&app, &state, trust.unwrap_or_default())?.check(&path)?;
    let options = options.unwrap_or_default();
    let key = hash_key(&[file_identity(&path)?.as_bytes(), serde_json::to_string(&options).unwrap_or_default().as_bytes()]);
    let cache_file = engine::media_cache(&app, "analysis")?.join(format!("{key}.json"));
    if let Ok(raw) = tokio::fs::read(&cache_file).await
        && let Ok(cached) = serde_json::from_slice::<Analysis>(&raw)
    {
        return Ok(cached);
    }
    let ff = ffmpeg(&app, &state).await?;
    let job = state.job(&job_id);
    let reporter = Reporter::new(&app, &job_id);
    let progress = progress_fn(&reporter);
    let cancel = job.handle.media.clone();
    let file = PathBuf::from(&path);
    // The beat tracker and envelope are CPU work: run on the blocking pool so no async worker stalls.
    let handle = tokio::runtime::Handle::current();
    let result = tokio::task::spawn_blocking(move || handle.block_on(analysis::analyze(&ff, &file, options, Some(progress), Some(&cancel))))
        .await
        .map_err(|e| AppError::new("internal", "Die Analyse ist abgestürzt.").with_detail(e.to_string()))?
        .map_err(media_error)?;
    if let Ok(raw) = serde_json::to_vec(&result) {
        let _ = tokio::fs::write(&cache_file, raw).await;
    }
    Ok(result)
}

/// Extracts JPEG thumbnails at the given source times into the cache (`<cache>/media/frames`, served by the
/// asset protocol) and returns their paths; `null` where a frame could not be extracted.
#[tauri::command]
pub async fn media_frames(
    app: AppHandle,
    state: State<'_, EngineState>,
    path: String,
    times_ms: Vec<u64>,
    max_width: Option<u32>,
    trust: Option<Trust>,
) -> AppResult<Vec<Option<String>>> {
    PathGate::new(&app, &state, trust.unwrap_or_default())?.check(&path)?;
    if times_ms.len() > 400 {
        return Err(AppError::invalid("Zu viele Vorschaubilder auf einmal."));
    }
    let width = max_width.unwrap_or(160).clamp(32, 1920);
    let identity = file_identity(&path)?;
    let dir = engine::media_cache(&app, "frames")?;
    let ff = ffmpeg(&app, &state).await?;
    let mut out = Vec::with_capacity(times_ms.len());
    for at in times_ms {
        let key = hash_key(&[identity.as_bytes(), &at.to_le_bytes(), &width.to_le_bytes()]);
        let target = dir.join(format!("{key}.jpg"));
        if tokio::fs::metadata(&target).await.is_ok_and(|m| m.len() > 0) {
            out.push(Some(target.to_string_lossy().into_owned()));
            continue;
        }
        match analysis::extract_frame(&ff, Path::new(&path), at, ImageFormat::Jpeg, Some(width), None).await {
            Ok(bytes) if !bytes.is_empty() => {
                tokio::fs::write(&target, bytes).await?;
                out.push(Some(target.to_string_lossy().into_owned()));
            }
            _ => out.push(None),
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------------------------------------

#[derive(Serialize)]
pub struct RenderResult {
    #[serde(flatten)]
    report: RenderReport,
    /// Hash of project, preset, subtitle file and source file versions (cache key, also for uploads).
    hash: String,
    /// True when an identical earlier render was reused.
    cached: bool,
}

fn parse_project(project: Value) -> AppResult<Project> {
    let mut project: Project = serde_json::from_value(project)
        .map_err(|e| AppError::new("invalid_project", "Das Projekt konnte nicht gelesen werden.").with_detail(e.to_string()))?;
    project.derive();
    Ok(project)
}

fn render_hash(project: &Project, preset: Preset, ass: Option<&str>, ffmpeg_version: &str) -> AppResult<String> {
    let mut parts: Vec<Vec<u8>> = vec![project.to_json().into_bytes(), format!("{preset:?}").into_bytes(), ffmpeg_version.as_bytes().to_vec()];
    for (_, path) in project.local_paths() {
        parts.push(file_identity(path).unwrap_or_else(|_| path.to_owned()).into_bytes());
    }
    if let Some(ass) = ass {
        parts.push(std::fs::read(ass)?);
    }
    let refs: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    Ok(hash_key(&refs))
}

fn preset_slug(preset: Preset) -> String {
    serde_json::to_value(preset).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_else(|| "render".into())
}

struct RenderJob {
    project: Value,
    preset: Preset,
    trust: Trust,
    subtitles_ass: Option<String>,
    output: Option<String>,
}

async fn run_render(app: &AppHandle, state: &EngineState, job_id: &str, job: RenderJob) -> AppResult<RenderResult> {
    let RenderJob { project, preset, trust, subtitles_ass, output } = job;
    let project = parse_project(project)?;
    let gate = PathGate::new(app, state, trust)?;
    gate.check_all(project.local_paths().into_iter().map(|(_, p)| p))?;
    if let Some(ass) = &subtitles_ass {
        gate.check(ass)?;
    }
    let ff = ffmpeg(app, state).await?;
    let hash = render_hash(&project, preset, subtitles_ass.as_deref(), &ff.version.raw)?;

    let (target, cache) = match output {
        Some(out) => {
            engine::plain_local_path(&out)?;
            let out = PathBuf::from(out);
            if out.file_name().is_none() || !out.is_absolute() {
                return Err(AppError::invalid("Ungültiger Zielpfad."));
            }
            (out, false)
        }
        None => (engine::media_cache(app, "renders")?.join(format!("{hash}-{}.mp4", preset_slug(preset))), true),
    };
    let report_file = target.with_extension("json");
    if cache
        && tokio::fs::metadata(&target).await.is_ok_and(|m| m.len() > 0)
        && let Ok(raw) = tokio::fs::read(&report_file).await
        && let Ok(report) = serde_json::from_slice::<Value>(&raw)
        && let Some(report) = cached_report(report, &target, preset)
    {
        return Ok(RenderResult { report, hash, cached: true });
    }

    // Render next to the target and move it into place only when complete, so a crash never leaves a
    // half-written file that looks like a finished render.
    let partial = target.with_extension("part.mp4");
    let running = state.job(job_id);
    let reporter = Reporter::new(app, job_id);
    let mut opts = RenderOptions::new(&partial, preset);
    opts.subtitles_ass = subtitles_ass.map(PathBuf::from);
    opts.work_dir = Some(engine::media_cache(app, "work")?.join(&hash));
    // Paths were checked by the gate above (which also allows files the user picked).
    opts.policy = SourcePolicy::trusted();
    let result = fanout_media::render(&ff, &project, &opts, Some(progress_fn(&reporter)), Some(&running.handle.media)).await;
    if let Some(dir) = &opts.work_dir {
        let _ = tokio::fs::remove_dir_all(dir).await;
    }
    let mut report = match result {
        Ok(r) => r,
        Err(e) => {
            let _ = tokio::fs::remove_file(&partial).await;
            return Err(media_error(e));
        }
    };
    if tokio::fs::try_exists(&target).await.unwrap_or(false) {
        tokio::fs::remove_file(&target).await?;
    }
    tokio::fs::rename(&partial, &target).await?;
    report.output = target.clone();
    if cache {
        let _ = tokio::fs::write(&report_file, serde_json::to_vec(&report_json(&report)).unwrap_or_default()).await;
    }
    reporter.emit("render", 1.0, None, None);
    Ok(RenderResult { report, hash, cached: false })
}

fn report_json(r: &RenderReport) -> Value {
    serde_json::json!({
        "duration_ms": r.duration_ms,
        "width": r.width,
        "height": r.height,
        "warnings": r.warnings,
        "measured_loudness": r.measured_loudness,
    })
}

fn cached_report(v: Value, output: &Path, preset: Preset) -> Option<RenderReport> {
    Some(RenderReport {
        output: output.to_path_buf(),
        preset,
        duration_ms: v.get("duration_ms")?.as_u64()?,
        width: u32::try_from(v.get("width")?.as_u64()?).ok()?,
        height: u32::try_from(v.get("height")?.as_u64()?).ok()?,
        measured_loudness: v.get("measured_loudness").and_then(|l| serde_json::from_value(l.clone()).ok()),
        warnings: v.get("warnings").and_then(|w| serde_json::from_value(w.clone()).ok()).unwrap_or_default(),
    })
}

/// Renders the project with a platform preset. Without `output` the result goes into the render cache
/// (`<cache>/media/renders/<hash>-<preset>.mp4`) and an identical earlier render is reused.
#[allow(clippy::too_many_arguments)] // Tauri command arguments are the IPC payload fields.
#[tauri::command]
pub async fn media_render(
    app: AppHandle,
    state: State<'_, EngineState>,
    job_id: String,
    project: Value,
    preset: Preset,
    trust: Option<Trust>,
    subtitles_ass: Option<String>,
    output: Option<String>,
) -> AppResult<RenderResult> {
    let job = RenderJob { project, preset, trust: trust.unwrap_or_default(), subtitles_ass, output };
    run_render(&app, &state, &job_id, job).await
}

/// Fast low-resolution render for the editor ("Vorschau rendern").
#[tauri::command]
pub async fn media_render_preview(
    app: AppHandle,
    state: State<'_, EngineState>,
    job_id: String,
    project: Value,
    trust: Option<Trust>,
    subtitles_ass: Option<String>,
) -> AppResult<RenderResult> {
    let job = RenderJob { project, preset: Preset::Preview, trust: trust.unwrap_or_default(), subtitles_ass, output: None };
    run_render(&app, &state, &job_id, job).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_german_with_stable_codes() {
        let e = media_error(MediaError::Cancelled);
        assert_eq!(e.code, "canceled");
        assert_eq!(e.message, "Abgebrochen.");
        let e = media_error(MediaError::FfmpegNotFound { searched: vec![] });
        assert_eq!(e.code, "ffmpeg_not_found");
        assert!(e.message.contains("Einstellungen"));
        let e = media_error(MediaError::InvalidProject(vec![ValidationError { path: "video[0].source".into(), kind: ValidationErrorKind::UnsafePath { reason: "scheme".into() } }]));
        assert_eq!(e.code, "invalid_project");
        assert!(e.message.contains("freigeben"));
        assert!(e.detail.unwrap().contains("unsafe_path"));
    }

    #[test]
    fn render_hash_depends_on_project_and_preset() {
        let p = Project::new(1080, 1920, 30.0);
        let a = render_hash(&p, Preset::Tiktok, None, "9.0").unwrap();
        assert_eq!(a, render_hash(&p, Preset::Tiktok, None, "9.0").unwrap());
        assert_ne!(a, render_hash(&p, Preset::Reels, None, "9.0").unwrap());
        let q = Project::new(1080, 1080, 30.0);
        assert_ne!(a, render_hash(&q, Preset::Tiktok, None, "9.0").unwrap());
        assert_eq!(preset_slug(Preset::Shorts), "shorts");
    }

    #[test]
    fn parses_projects_from_the_frontend() {
        let p = parse_project(serde_json::json!({
            "version": 1, "canvas": { "width": 1080, "height": 1920, "fps": 30 },
            "video": [{ "source": { "kind": "path", "path": "a.mp4" }, "in_ms": 0, "out_ms": 2000 }],
            "markers": [{ "id": "m1", "at_ms": 500, "kind": "beat", "status": "accepted" }],
            "unknown_extension": true
        }))
        .unwrap();
        assert_eq!(p.duration_ms, 2000);
        assert!(parse_project(serde_json::json!({ "version": 1 })).is_err());
    }

    /// End to end with a real ffmpeg (skipped without one; set `FANOUT_FFMPEG` to a binary or folder): a test
    /// clip, a music track and a logo, in the JSON shape the editor writes, rendered as preview and for TikTok.
    #[tokio::test]
    async fn editor_project_renders_with_ffmpeg() {
        let opts = LocateOptions { configured: std::env::var_os("FANOUT_FFMPEG").map(PathBuf::from), data_dir: None };
        let Ok(ff) = Ffmpeg::locate(&opts).await else {
            eprintln!("skipping: no ffmpeg");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.mp4");
        let music = dir.path().join("music.wav");
        let logo = dir.path().join("logo.png");
        let make = |args: Vec<String>| {
            let status = std::process::Command::new(&ff.ffmpeg).args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).status().unwrap();
            assert!(status.success());
        };
        let s = |p: &Path| p.to_string_lossy().into_owned();
        make(["-f", "lavfi", "-i", "testsrc=size=540x960:rate=30:duration=4", "-f", "lavfi", "-i", "sine=frequency=440:duration=4", "-shortest", "-pix_fmt", "yuv420p", &s(&clip)].map(String::from).to_vec());
        make(["-f", "lavfi", "-i", "sine=frequency=220:duration=6", &s(&music)].map(String::from).to_vec());
        make(["-f", "lavfi", "-i", "color=c=red:size=64x64", "-frames:v", "1", &s(&logo)].map(String::from).to_vec());
        let project = serde_json::json!({
            "version": 1, "canvas": { "width": 540, "height": 960, "fps": 30 }, "duration_ms": 0,
            "video": [
                { "id": "clip_a", "source": { "kind": "path", "path": s(&clip) }, "in_ms": 0, "out_ms": 1500 },
                { "id": "clip_b", "source": { "kind": "path", "path": s(&clip) }, "in_ms": 2500, "out_ms": 4000, "transition_in": { "kind": "crossfade", "duration_ms": 300 } }
            ],
            "overlays": [],
            "audio": [{ "id": "aud_1", "source": { "kind": "path", "path": s(&music) }, "role": "music", "start_ms": 0, "in_ms": 0, "out_ms": 2700, "gain_db": -12, "duck": true, "fade_in_ms": 300, "fade_out_ms": 500 }],
            "subtitles": null, "intro": null, "outro": null,
            "watermark": { "source": { "kind": "path", "path": s(&logo) }, "position": "bottom_right", "opacity": 0.8, "size": 0.15, "margin": 0.03 },
            "audio_fx": { "loudness_lufs": -14, "denoise": true, "dereverb": false },
            "markers": [{ "id": "mrk_1", "at_ms": 500, "kind": "beat", "status": "accepted", "origin": "analysis", "duration_ms": null }]
        });
        let project = parse_project(project).unwrap();
        assert_eq!(project.timeline_ms(), 2700);
        for preset in [Preset::Preview, Preset::Tiktok] {
            let out = dir.path().join(format!("{}.mp4", preset_slug(preset)));
            let report = fanout_media::render(&ff, &project, &RenderOptions::new(&out, preset), None, None).await.unwrap();
            let info = fanout_media::probe(&ff, &out, None).await.unwrap();
            assert!(info.has_audio);
            assert!((info.duration_ms as i64 - 2700).abs() < 200, "{preset:?}: {} ms", info.duration_ms);
            if preset == Preset::Tiktok {
                assert_eq!((report.width, report.height), (1080, 1920));
            }
        }
    }

    #[test]
    fn cached_reports_round_trip() {
        let report = RenderReport {
            output: PathBuf::from("x.mp4"),
            preset: Preset::Youtube,
            duration_ms: 1200,
            width: 1920,
            height: 1080,
            measured_loudness: None,
            warnings: vec!["w".into()],
        };
        let back = cached_report(report_json(&report), Path::new("y.mp4"), Preset::Youtube).unwrap();
        assert_eq!(back.duration_ms, 1200);
        assert_eq!(back.output, PathBuf::from("y.mp4"));
        assert_eq!(back.warnings, vec!["w".to_string()]);
    }
}
