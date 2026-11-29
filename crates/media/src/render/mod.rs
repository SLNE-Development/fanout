//! Rendering a [`Project`] to a file with ffmpeg.

pub mod graph;
pub mod presets;
pub mod text;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::Serialize;

pub use graph::{Facts, GraphOptions, LoudnormStage, Plan, SourceFacts, build as build_plan, secs};
pub use presets::{EncodeSettings, Preset};

use crate::analysis::Loudness;
use crate::analysis::filters::parse_loudnorm_json;
use crate::error::{MediaError, Result};
use crate::ffmpeg::Ffmpeg;
pub use crate::paths::SourcePolicy;
use crate::probe::probe;
use crate::process::{self, CancellationToken, Progress, ProgressFn, Stage, emit};
use crate::project::{MediaSource, Project, ValidationError, ValidationErrorKind};

#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub output: PathBuf,
    pub preset: Preset,
    /// ASS file to burn in (written by `crates/transcribe`); used when `subtitles.burn_in` is set.
    pub subtitles_ass: Option<PathBuf>,
    /// Font for text overlays without their own font file. Default: Arial on Windows/macOS,
    /// fontconfig's default on Linux.
    pub default_font: Option<PathBuf>,
    /// Directory for temporary files (filter script, text files). Default: a fresh temp dir.
    pub work_dir: Option<PathBuf>,
    /// Which paths the project may reference. Default: trusted (local project opened by the user).
    /// Use [`SourcePolicy::restricted`] for projects from the Hub or an agent.
    pub policy: SourcePolicy,
}

impl RenderOptions {
    pub fn new(output: impl Into<PathBuf>, preset: Preset) -> RenderOptions {
        RenderOptions {
            output: output.into(),
            preset,
            subtitles_ass: None,
            default_font: None,
            work_dir: None,
            policy: SourcePolicy::trusted(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RenderReport {
    pub output: PathBuf,
    pub preset: Preset,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    /// Loudness of the mix before normalisation (two-pass presets only).
    pub measured_loudness: Option<Loudness>,
    /// Non-fatal problems, e.g. "longer than the platform allows".
    pub warnings: Vec<String>,
}

/// Probes every local source of the project.
pub async fn collect_facts(
    ff: &Ffmpeg,
    project: &Project,
    cancel: Option<&CancellationToken>,
) -> Result<Facts> {
    let mut facts = Facts::new();
    for source in project.sources() {
        let path = match source {
            MediaSource::Path { path } => path,
            other => return Err(MediaError::UnresolvedSource(other.to_string())),
        };
        if facts.contains_key(path) {
            continue;
        }
        let info = probe(ff, Path::new(path), cancel).await?;
        let (width, height) = info
            .video
            .as_ref()
            .map(|v| (v.display_width, v.display_height))
            .unwrap_or((0, 0));
        facts.insert(
            path.clone(),
            SourceFacts {
                duration_ms: info.duration_ms,
                has_audio: info.has_audio,
                has_video: info.video.is_some(),
                is_image: info.is_image,
                width,
                height,
            },
        );
    }
    Ok(facts)
}

fn platform_default_font() -> Option<PathBuf> {
    let candidates: &[&str] = if cfg!(windows) {
        &[
            r"C:\Windows\Fonts\arial.ttf",
            r"C:\Windows\Fonts\segoeui.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/Library/Fonts/Arial.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
        ]
    } else {
        &[]
    };
    candidates.iter().map(PathBuf::from).find(|p| p.is_file())
}

fn ffmpeg_args(ff: &Ffmpeg, plan: &Plan, script: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-y".into(),
        "-loglevel".into(),
        "info".into(),
    ];
    for input in &plan.inputs {
        args.extend(input.pre_args.iter().map(OsString::from));
        args.extend(crate::paths::input_args(Path::new(&input.path)));
    }
    if ff.version.major() >= 7 {
        args.push("-/filter_complex".into());
    } else {
        args.push("-filter_complex_script".into());
    }
    args.push(script.as_os_str().into());
    args
}

async fn run_plan(
    ff: &Ffmpeg,
    plan: &Plan,
    work_dir: &Path,
    name: &str,
    tail: Vec<OsString>,
    cancel: Option<&CancellationToken>,
    on_us: impl FnMut(u64) + Send,
) -> Result<String> {
    for (path, content) in &plan.files {
        tokio::fs::write(path, content).await?;
    }
    let script = work_dir.join(format!("{name}.txt"));
    tokio::fs::write(&script, &plan.filter).await?;
    let mut args = ffmpeg_args(ff, plan, &script);
    args.extend(tail);
    process::run_ffmpeg_progress(&ff.ffmpeg, &args, cancel, on_us).await
}

fn to_os(v: &[&str]) -> Vec<OsString> {
    v.iter().map(OsString::from).collect()
}

/// Renders `project` to `opts.output`. Validates, probes sources, measures loudness (two-pass
/// presets), then encodes. On error or cancellation the partial output file is removed.
pub async fn render(
    ff: &Ffmpeg,
    project: &Project,
    opts: &RenderOptions,
    progress: Option<ProgressFn>,
    cancel: Option<&CancellationToken>,
) -> Result<RenderReport> {
    project.validate().map_err(MediaError::InvalidProject)?;
    let mut path_errors = project.check_policy(&opts.policy).err().unwrap_or_default();
    for (field, p) in [
        ("subtitles_ass", opts.subtitles_ass.as_ref()),
        ("default_font", opts.default_font.as_ref()),
    ] {
        if let Some(p) = p
            && let Err(problem) = opts.policy.check(&p.to_string_lossy())
        {
            path_errors.push(ValidationError {
                path: field.to_string(),
                kind: ValidationErrorKind::UnsafePath {
                    reason: problem.code().to_string(),
                },
            });
        }
    }
    if !path_errors.is_empty() {
        return Err(MediaError::InvalidProject(path_errors));
    }
    let facts = collect_facts(ff, project, cancel).await?;
    let settings = opts.preset.settings(&project.canvas);

    let temp;
    let work_dir = match &opts.work_dir {
        Some(d) => {
            tokio::fs::create_dir_all(d).await?;
            d.clone()
        }
        None => {
            temp = tempfile::Builder::new()
                .prefix("fanout-render-")
                .tempdir()?;
            temp.path().to_path_buf()
        }
    };
    let default_font = opts.default_font.clone().or_else(platform_default_font);
    let mut graph_opts = GraphOptions {
        settings: &settings,
        subtitles_ass: opts.subtitles_ass.as_deref(),
        work_dir: &work_dir,
        default_font: default_font.as_deref(),
        loudnorm: LoudnormStage::Off,
        audio_only: false,
    };
    let mut warnings = Vec::new();
    let mut measured_loudness = None;
    let target = project.audio_fx.loudness_lufs;

    // Pass 1: loudness of the final mix.
    let measure_share = if settings.two_pass_loudnorm && target.is_some() {
        0.2
    } else {
        0.0
    };
    if let (Some(t), true) = (target, settings.two_pass_loudnorm) {
        graph_opts.loudnorm = LoudnormStage::Measure { target: t };
        graph_opts.audio_only = true;
        let plan = graph::build(project, &facts, &graph_opts)?;
        let total_us = (plan.duration_ms * 1000).max(1);
        let mut tail = vec!["-map".into(), plan.audio_out.clone().into()];
        tail.extend(to_os(&[
            "-progress",
            "pipe:1",
            "-nostats",
            "-f",
            "null",
            "-",
        ]));
        let stderr = run_plan(ff, &plan, &work_dir, "measure", tail, cancel, |us| {
            emit(
                progress.as_ref(),
                Progress {
                    stage: Stage::Measure,
                    fraction: measure_share * (us as f64 / total_us as f64).min(1.0),
                    done: Some(us / 1000),
                    total: Some(plan.duration_ms),
                },
            )
        })
        .await?;
        let m = parse_loudnorm_json(&stderr)?;
        measured_loudness = Some(m);
        graph_opts.audio_only = false;
        graph_opts.loudnorm = if m.integrated_lufs <= -70.0 {
            warnings.push("audio is silent, loudness normalisation skipped".to_string());
            LoudnormStage::Off
        } else {
            LoudnormStage::Apply {
                target: t,
                measured: m,
            }
        };
    } else if let Some(t) = target {
        graph_opts.loudnorm = LoudnormStage::Dynamic { target: t };
    }

    // Pass 2: encode.
    let plan = graph::build(project, &facts, &graph_opts)?;
    warnings.extend(plan.notes.iter().cloned());
    if let Some(max) = settings.max_duration_ms
        && plan.duration_ms > max
    {
        warnings.push(format!(
            "duration {} s exceeds the {:?} limit of {} s",
            plan.duration_ms / 1000,
            opts.preset,
            max / 1000
        ));
    }
    if let Some(parent) = opts.output.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await?;
    }
    let total_us = (plan.duration_ms * 1000).max(1);
    let mut tail: Vec<OsString> = vec![
        "-map".into(),
        plan.video_out.clone().unwrap_or_default().into(),
        "-map".into(),
        plan.audio_out.clone().into(),
    ];
    tail.extend(settings.video_args.iter().map(OsString::from));
    tail.push("-r".into());
    tail.push(graph::num(settings.fps).into());
    tail.extend(settings.audio_args.iter().map(OsString::from));
    tail.extend(to_os(&[
        "-movflags",
        "+faststart",
        "-progress",
        "pipe:1",
        "-nostats",
    ]));
    tail.push(crate::paths::file_url(&opts.output));
    let result = run_plan(ff, &plan, &work_dir, "render", tail, cancel, |us| {
        emit(
            progress.as_ref(),
            Progress {
                stage: Stage::Render,
                fraction: measure_share
                    + (1.0 - measure_share) * (us as f64 / total_us as f64).min(1.0),
                done: Some(us / 1000),
                total: Some(plan.duration_ms),
            },
        )
    })
    .await;
    if let Err(e) = result {
        let _ = tokio::fs::remove_file(&opts.output).await;
        return Err(e);
    }
    emit(
        progress.as_ref(),
        Progress {
            stage: Stage::Render,
            fraction: 1.0,
            done: Some(plan.duration_ms),
            total: Some(plan.duration_ms),
        },
    );
    Ok(RenderReport {
        output: opts.output.clone(),
        preset: opts.preset,
        duration_ms: plan.duration_ms,
        width: settings.out_width,
        height: settings.out_height,
        measured_loudness,
        warnings,
    })
}

/// Fast low-resolution render for the editor preview (see [`Preset::Preview`]).
pub async fn render_preview(
    ff: &Ffmpeg,
    project: &Project,
    output: impl Into<PathBuf>,
    subtitles_ass: Option<PathBuf>,
    progress: Option<ProgressFn>,
    cancel: Option<&CancellationToken>,
) -> Result<RenderReport> {
    let mut opts = RenderOptions::new(output, Preset::Preview);
    opts.subtitles_ass = subtitles_ass;
    render(ff, project, &opts, progress, cancel).await
}
