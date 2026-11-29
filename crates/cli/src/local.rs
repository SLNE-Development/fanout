//! Local tools shared by the CLI and the MCP server: probing, analysis, frames, rendering,
//! transcription, cut suggestions, local-LLM helpers and music. Nothing here talks to the Hub.
//!
//! [`Ctx`] carries the access mode. The CLI runs **trusted** (the user typed the paths). The MCP server
//! runs **restricted**: every input and output path must be inside a folder allowed with
//! `fanout config allow-folder <path>` or the Fanout cache dir (`fanout_media::SourcePolicy`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fanout_connect::Settings;
use fanout_media::analysis::{self, AnalyzeOptions, ImageFormat};
use fanout_media::paths::check_local_path;
use fanout_media::{Ffmpeg, Preset, Project, RenderOptions, SourcePolicy};
use fanout_transcribe::{
    CueOptions, CutOptions, Language, SubtitleStyle, TranscribeOptions, Transcriber, Transcript,
    WhisperModel,
};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config;
use crate::error::{Error, Result};

/// Default whisper model when none is configured.
pub const DEFAULT_MODEL: &str = "small";

pub struct Ctx {
    pub settings: Settings,
    /// `None` = trusted (CLI); `Some` = restricted (MCP / agents).
    pub policy: Option<SourcePolicy>,
    /// Trusted mode only: overwrite existing output files (`--force`).
    pub force: bool,
}

fn allow_hint() -> String {
    "Ordner freigeben mit `fanout config allow-folder <ordner>` (im Terminal, nicht durch Claude) und den MCP-Server neu starten.".into()
}

impl Ctx {
    pub fn trusted(settings: Settings) -> Ctx {
        Ctx {
            settings,
            policy: None,
            force: false,
        }
    }

    pub fn restricted(settings: Settings) -> Result<Ctx> {
        let policy = config::agent_policy(&settings)?;
        Ok(Ctx {
            settings,
            policy: Some(policy),
            force: false,
        })
    }

    pub fn is_restricted(&self) -> bool {
        self.policy.is_some()
    }

    /// An existing input file, checked against the policy. Returns the path to use.
    pub fn input(&self, path: &str) -> Result<PathBuf> {
        check_local_path(path).map_err(|p| {
            Error::new(
                "unsafe_path",
                format!("Unzulässiger Pfad „{path}“ ({}).", p.code()),
            )
        })?;
        match &self.policy {
            None => {
                let p = PathBuf::from(path);
                if !p.exists() {
                    return Err(Error::new("not_found", format!("Datei nicht gefunden: {path}")));
                }
                Ok(p)
            }
            Some(policy) => match policy.check(path) {
                Ok(Some(real)) => Ok(fanout_connect::settings::strip_verbatim(real)),
                Ok(None) => Ok(PathBuf::from(path)),
                Err(problem) if problem.code() == "not_found" => Err(Error::new("not_found", format!("Datei nicht gefunden: {path}"))),
                Err(_) => Err(Error::new(
                    "path_not_allowed",
                    format!("Kein Zugriff auf „{path}“: Der Ordner ist nicht freigegeben (freigegeben: {}).", config::describe_folders(&self.settings)),
                )
                .with_hint(allow_hint())),
            },
        }
    }

    /// Where to write a result. `requested` = user/agent choice, else `<cache>/cli/<sub>/<name>`.
    /// Restricted: the folder must be inside an allowed root, and existing files outside the cache are
    /// never overwritten.
    pub fn output(&self, requested: Option<&str>, sub: &str, name: &str) -> Result<PathBuf> {
        let cache = config::cache_dir()?;
        let path = match requested.filter(|r| !r.trim().is_empty()) {
            Some(r) => {
                check_local_path(r).map_err(|p| {
                    Error::new(
                        "unsafe_path",
                        format!("Unzulässiger Pfad „{r}“ ({}).", p.code()),
                    )
                })?;
                PathBuf::from(r)
            }
            None => {
                let dir = cache.join(sub);
                std::fs::create_dir_all(&dir)?;
                return Ok(dir.join(name));
            }
        };
        let Some(policy) = &self.policy else {
            if path.exists() && !self.force {
                return Err(
                    Error::new("exists", format!("{} existiert schon.", path.display())).with_hint(
                        "Mit --force überschreiben oder einen anderen Dateinamen wählen.",
                    ),
                );
            }
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)?;
            }
            return Ok(path);
        };
        let parent = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let file = path
            .file_name()
            .ok_or_else(|| Error::invalid("Ausgabepfad ohne Dateinamen."))?;
        let real_parent = std::fs::canonicalize(parent).map_err(|_| {
            Error::new(
                "not_found",
                format!("Ausgabeordner existiert nicht: {}", parent.display()),
            )
        })?;
        let inside =
            |root: &PathBuf| std::fs::canonicalize(root).is_ok_and(|r| real_parent.starts_with(&r));
        if !policy.allowed_roots.iter().any(inside) {
            return Err(Error::new(
                "path_not_allowed",
                format!(
                    "Kein Schreibzugriff auf „{}“: Der Ordner ist nicht freigegeben.",
                    parent.display()
                ),
            )
            .with_hint(allow_hint()));
        }
        let out = fanout_connect::settings::strip_verbatim(real_parent.join(file));
        let in_cache = std::fs::canonicalize(&cache).is_ok_and(|c| real_parent.starts_with(c));
        if out.exists() && !in_cache {
            return Err(Error::new(
                "exists",
                format!(
                    "{} existiert schon – bitte einen neuen Dateinamen wählen.",
                    out.display()
                ),
            ));
        }
        Ok(out)
    }

    pub async fn ffmpeg(&self) -> Result<Ffmpeg> {
        config::ffmpeg(&self.settings).await
    }

    pub fn localai(&self) -> Result<fanout_localai::LocalAi> {
        Ok(fanout_localai::LocalAi::new(config::localai(
            &self.settings,
        ))?)
    }

    pub fn model_id(&self, requested: Option<&str>) -> String {
        requested
            .map(str::to_owned)
            .or_else(|| self.settings.whisper_model.clone())
            .unwrap_or_else(|| DEFAULT_MODEL.to_owned())
    }
}

fn to_value<T: Serialize>(v: &T) -> Result<Value> {
    Ok(serde_json::to_value(v)?)
}

fn file_stem(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "ergebnis".into())
}

// ---------------------------------------------------------------------------------------------
// Media
// ---------------------------------------------------------------------------------------------

pub async fn probe(ctx: &Ctx, path: &str) -> Result<Value> {
    let p = ctx.input(path)?;
    let ff = ctx.ffmpeg().await?;
    to_value(&fanout_media::probe(&ff, &p, None).await?)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AnalyzeArgs {
    /// Keep the full energy envelope (large); otherwise only its summary is returned.
    pub full: bool,
    pub no_scenes: bool,
    pub no_beats: bool,
}

pub async fn analyze(
    ctx: &Ctx,
    path: &str,
    args: AnalyzeArgs,
    progress: Option<fanout_media::ProgressFn>,
) -> Result<Value> {
    let p = ctx.input(path)?;
    let ff = ctx.ffmpeg().await?;
    let mut opts = AnalyzeOptions::default();
    if args.no_scenes {
        opts.scene_threshold = None;
    }
    if args.no_beats {
        opts.beats = false;
    }
    let a = analysis::analyze(&ff, &p, opts, progress, None).await?;
    let mut v = to_value(&a)?;
    if a.info.has_audio
        && let Ok(pcm) = analysis::decode_mono(&ff, &p, 16_000, None, None).await
    {
        v["speech"] = to_value(&analysis::estimate_speech(&pcm))?;
    }
    if !args.full {
        if let Some(e) = &a.energy {
            v["energy"] = json!({
                "hop_ms": e.hop_ms,
                "values": e.normalized.len(),
                "note": "Hüllkurve gekürzt; mit full=true vollständig.",
            });
        }
        if let Some(b) = v.get_mut("beats").and_then(Value::as_object_mut)
            && let Some(Value::Array(on)) = b.get("onsets_ms")
            && on.len() > 400
        {
            let n = on.len();
            b.insert("onsets_ms".into(), json!(format!("{n} Onsets (gekürzt)")));
        }
    }
    Ok(v)
}

pub async fn beats(ctx: &Ctx, path: &str) -> Result<Value> {
    let p = ctx.input(path)?;
    let ff = ctx.ffmpeg().await?;
    let pcm = analysis::decode_mono(&ff, &p, analysis::ANALYSIS_SAMPLE_RATE, None, None).await?;
    let b = tokio::task::spawn_blocking(move || analysis::analyze_beats(&pcm))
        .await
        .map_err(|e| Error::new("internal", e.to_string()))?;
    to_value(&b)
}

/// Extracts frames as JPEG. `times_ms` empty → `count` frames spread evenly. Returns `(path, bytes)`.
pub async fn frames(
    ctx: &Ctx,
    path: &str,
    times_ms: &[u64],
    count: usize,
    max_width: u32,
    out_dir: Option<&str>,
) -> Result<Vec<(PathBuf, u64, Vec<u8>)>> {
    let p = ctx.input(path)?;
    let ff = ctx.ffmpeg().await?;
    let times: Vec<u64> = if times_ms.is_empty() {
        let info = fanout_media::probe(&ff, &p, None).await?;
        let n = count.clamp(1, 24) as u64;
        let d = info.duration_ms.max(1);
        (0..n).map(|i| d * (2 * i + 1) / (2 * n)).collect()
    } else {
        times_ms.iter().copied().take(24).collect()
    };
    let stem = file_stem(&p);
    let mut out = Vec::new();
    for t in times {
        let bytes = analysis::extract_frame(
            &ff,
            &p,
            t,
            ImageFormat::Jpeg,
            Some(max_width.clamp(64, 1920)),
            None,
        )
        .await?;
        let name = format!("{stem}-{t}ms.jpg");
        let target = match out_dir {
            Some(d) => ctx.output(
                Some(&Path::new(d).join(&name).to_string_lossy()),
                "frames",
                &name,
            )?,
            None => ctx.output(None, "frames", &name)?,
        };
        std::fs::write(&target, &bytes)?;
        out.push((target, t, bytes));
    }
    Ok(out)
}

/// Loads a project from a JSON string or a file.
pub fn load_project(ctx: &Ctx, project: &str) -> Result<Project> {
    let raw = if project.trim_start().starts_with('{') {
        project.to_owned()
    } else {
        std::fs::read_to_string(ctx.input(project)?)?
    };
    let mut p = Project::from_json(&raw)
        .map_err(|e| Error::invalid(format!("Projektdatei ungültig: {e}")))?;
    p.derive();
    Ok(p)
}

pub fn parse_preset(s: &str) -> Result<Preset> {
    serde_json::from_value(json!(s.to_ascii_lowercase())).map_err(|_| {
        Error::invalid(format!(
            "Unbekanntes Format „{s}“ – youtube, shorts, reels, tiktok, master oder preview."
        ))
    })
}

pub async fn render(
    ctx: &Ctx,
    project: &str,
    preset: &str,
    output: Option<&str>,
    progress: Option<fanout_media::ProgressFn>,
) -> Result<Value> {
    let p = load_project(ctx, project)?;
    let preset = parse_preset(preset)?;
    render_project(ctx, &p, preset, output, progress).await
}

/// Renders a loaded project. Burned-in subtitles (`subtitles.burn_in`, per preset as in the Studio) are written
/// as an ASS file next to the render first.
pub async fn render_project(
    ctx: &Ctx,
    p: &Project,
    preset: Preset,
    output: Option<&str>,
    progress: Option<fanout_media::ProgressFn>,
) -> Result<Value> {
    let preset_name = serde_json::to_value(preset)?
        .as_str()
        .unwrap_or("video")
        .to_owned();
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let out = ctx.output(
        output,
        "renders",
        &format!("render-{preset_name}-{stamp}.mp4"),
    )?;
    if let Err(errors) = p.validate() {
        return Err(Error::invalid(format!(
            "Projekt ungültig: {}",
            serde_json::to_string(&errors)?
        )));
    }
    let ff = ctx.ffmpeg().await?;
    let mut opts = RenderOptions::new(&out, preset);
    if let Some(policy) = &ctx.policy {
        opts.policy = policy.clone();
    }
    if burn_in_for(p, &preset_name) {
        let subs = p.subtitles.as_ref().expect("burn_in_for checks subtitles");
        let t = cues_to_transcript(&subs.cues, subs.language.as_deref().unwrap_or("de"));
        let ass = fanout_transcribe::to_ass(
            &t,
            &ass_style(&subs.style, p.canvas.width, p.canvas.height),
            p.canvas.width,
            p.canvas.height,
        );
        let path = ctx.output(None, "subtitles", &format!("burn-in-{stamp}.ass"))?;
        std::fs::write(&path, ass)?;
        opts.subtitles_ass = Some(path);
    }
    let report = fanout_media::render(&ff, p, &opts, progress, None).await?;
    to_value(&report)
}

/// Whether a render with `preset` burns the subtitles in (Studio rule: TikTok/Reels/Shorts follow `burn_in`,
/// YouTube long-form only when set per preset; overrides in `burn_in_presets`).
pub fn burn_in_for(p: &Project, preset: &str) -> bool {
    let Some(subs) = p.subtitles.as_ref().filter(|s| !s.cues.is_empty()) else {
        return false;
    };
    match preset {
        "master" | "preview" => subs.burn_in,
        "youtube" => subs.burn_in_presets.get(preset).copied().unwrap_or(false),
        _ => subs
            .burn_in_presets
            .get(preset)
            .copied()
            .unwrap_or(subs.burn_in),
    }
}

/// Project cues as a transcript for the ASS writer (one segment per cue keeps the cue boundaries).
pub fn cues_to_transcript(cues: &[fanout_media::project::Cue], language: &str) -> Transcript {
    Transcript {
        language: language.to_owned(),
        segments: cues
            .iter()
            .map(|c| fanout_transcribe::Segment {
                start_ms: c.start_ms,
                end_ms: c.end_ms,
                text: c.text.clone(),
                words: c
                    .words
                    .iter()
                    .map(|w| fanout_transcribe::Word {
                        start_ms: w.start_ms,
                        end_ms: w.end_ms,
                        text: w.text.clone(),
                        prob: 1.0,
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Maps the project's subtitle style onto the ASS writer's style (as the Studio's `toAssStyle`).
pub fn ass_style(
    s: &fanout_media::project::SubtitleStyle,
    width: u32,
    height: u32,
) -> SubtitleStyle {
    use fanout_media::project::{KaraokeMode as K, SubtitlePosition as P};
    use fanout_transcribe::{Color, KaraokeMode, Position};
    let d = SubtitleStyle::default();
    let color = |v: &str, fallback: Color| Color::parse(v).unwrap_or(fallback);
    let mode = s
        .karaoke_mode
        .unwrap_or(if s.karaoke { K::WordHighlight } else { K::None });
    SubtitleStyle {
        font_family: s.font.clone(),
        font_size: s.font_size,
        bold: s.bold,
        primary_color: color(&s.primary_color, d.primary_color),
        highlight_color: color(&s.highlight_color, d.highlight_color),
        outline_color: color(&s.outline_color, d.outline_color),
        back_color: s
            .back_color
            .as_deref()
            .map(|c| color(c, d.back_color))
            .unwrap_or(d.back_color),
        outline_width: s.outline_width,
        shadow: s.shadow,
        position: match s.position {
            P::Top => Position::Top,
            P::Center => Position::Center,
            P::Bottom => Position::Bottom,
        },
        margin: (s.margin_v * height as f64).round() as u32,
        margin_h: (width as f64 * 0.0556).round() as u32,
        max_chars_per_line: s.max_chars_per_line.max(1) as usize,
        max_lines: s.max_lines.max(1) as usize,
        uppercase: s.uppercase,
        karaoke: match mode {
            K::None => KaraokeMode::None,
            K::Karaoke => KaraokeMode::Karaoke,
            K::WordHighlight => KaraokeMode::WordHighlight,
            K::WordPop => KaraokeMode::WordPop,
        },
        background_box: s.background_box,
    }
}

// ---------------------------------------------------------------------------------------------
// Transcription
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct TranscribeArgs {
    pub model: Option<String>,
    /// `auto` or an ISO code; default German.
    pub language: Option<String>,
    /// Download the model if missing (hundreds of MB).
    pub download: bool,
    pub initial_prompt: Option<String>,
}

fn cache_key(p: &Path, extra: &str) -> String {
    let meta = std::fs::metadata(p).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let h = Sha256::digest(format!("{}|{size}|{mtime}|{extra}", p.display()).as_bytes());
    h.iter().take(10).map(|b| format!("{b:02x}")).collect()
}

/// Ensures the model is present (downloading if allowed) and returns its path.
pub async fn ensure_model(
    id: &str,
    download: bool,
    progress: impl FnMut(fanout_transcribe::DownloadProgress) + Send,
) -> Result<PathBuf> {
    let model = WhisperModel::from_id(id).map_err(|_| {
        Error::invalid(format!(
            "Unbekanntes Modell „{id}“ – base, small, medium oder large-v3-turbo."
        ))
    })?;
    let dir = config::models_dir()?;
    if model.is_downloaded(&dir) {
        return Ok(model.path_in(&dir));
    }
    if !download {
        return Err(Error::new(
            "model_missing",
            format!(
                "Das Sprachmodell „{id}“ ist noch nicht geladen ({} MB).",
                model.size_bytes() / 1_000_000
            ),
        )
        .with_hint(format!(
            "Mit `fanout models download {id}` laden (oder download_model=true)."
        )));
    }
    Ok(fanout_transcribe::download_model(model, &dir, progress, None).await?)
}

/// Transcribes a media file (or loads a transcript JSON). Results are cached per file + model + language.
/// Returns the transcript and the path of its JSON.
pub async fn transcribe(
    ctx: &Ctx,
    path: &str,
    args: &TranscribeArgs,
    progress: Option<Box<dyn FnMut(u8) + Send>>,
) -> Result<(Transcript, PathBuf)> {
    let p = ctx.input(path)?;
    if p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        let t: Transcript = serde_json::from_str(&std::fs::read_to_string(&p)?)
            .map_err(|e| Error::invalid(format!("Keine Transkript-Datei: {e}")))?;
        return Ok((t, p));
    }
    let model_id = ctx.model_id(args.model.as_deref());
    let lang = args.language.clone().unwrap_or_else(|| "de".into());
    let cached = config::cache_dir()?.join("transcripts").join(format!(
        "{}-{}.json",
        file_stem(&p),
        // v2: DTW word times and non-speech filtering (older cached transcripts have drifting words and "[Musik]").
        cache_key(&p, &format!("v2|{model_id}|{lang}"))
    ));
    if let Ok(raw) = std::fs::read_to_string(&cached)
        && let Ok(t) = serde_json::from_str::<Transcript>(&raw)
    {
        return Ok((t, cached));
    }
    let model_path = ensure_model(&model_id, args.download, |_| {}).await?;
    let ff = ctx.ffmpeg().await?;
    let pcm = fanout_transcribe::decode_with_ffmpeg(&ff.ffmpeg, &p, None).await?;
    let transcriber = Arc::new(
        tokio::task::spawn_blocking(move || Transcriber::load(&model_path))
            .await
            .map_err(|e| Error::new("internal", e.to_string()))??,
    );
    let opts = TranscribeOptions {
        language: if lang == "auto" {
            Language::Auto
        } else {
            Language::Code(lang)
        },
        initial_prompt: args.initial_prompt.clone(),
        ..Default::default()
    };
    let t = fanout_transcribe::transcribe_blocking(transcriber, pcm, opts, progress, None).await?;
    if let Some(dir) = cached.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&cached, serde_json::to_string(&t)?)?;
    Ok((t, cached))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleFormat {
    Srt,
    Vtt,
    Ass,
}

impl SubtitleFormat {
    pub fn parse(s: &str) -> Result<SubtitleFormat> {
        match s.to_ascii_lowercase().as_str() {
            "srt" => Ok(SubtitleFormat::Srt),
            "vtt" => Ok(SubtitleFormat::Vtt),
            "ass" => Ok(SubtitleFormat::Ass),
            _ => Err(Error::invalid(format!(
                "Unbekanntes Untertitelformat „{s}“ – srt, vtt oder ass."
            ))),
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            SubtitleFormat::Srt => "srt",
            SubtitleFormat::Vtt => "vtt",
            SubtitleFormat::Ass => "ass",
        }
    }
}

/// ASS look without an explicit style: the shipped short-form look with word highlighting (what `--ass`
/// promises), with wider lines and a smaller font on landscape video.
pub fn default_ass_style(size: (u32, u32)) -> SubtitleStyle {
    let mut s = SubtitleStyle {
        karaoke: fanout_transcribe::KaraokeMode::WordHighlight,
        ..Default::default()
    };
    if size.0 > size.1 {
        s.font_size = (size.1 as f64 * 0.06).round() as u32;
        s.margin = (size.1 as f64 * 0.08).round() as u32;
        s.margin_h = (size.0 as f64 * 0.05).round() as u32;
        s.max_chars_per_line = 42;
    }
    s
}

/// Display size of a video (rotation applied) for the ASS script; 1080×1920 for audio, images, transcripts.
pub async fn subtitle_canvas(ctx: &Ctx, path: &str) -> (u32, u32) {
    const FALLBACK: (u32, u32) = (1080, 1920);
    if path.to_ascii_lowercase().ends_with(".json") {
        return FALLBACK;
    }
    let (Ok(p), Ok(ff)) = (ctx.input(path), ctx.ffmpeg().await) else {
        return FALLBACK;
    };
    match fanout_media::probe(&ff, &p, None).await {
        Ok(info) => match info.video {
            Some(v) if !info.is_image && v.display_width > 0 && v.display_height > 0 => {
                (v.display_width, v.display_height)
            }
            _ => FALLBACK,
        },
        Err(_) => FALLBACK,
    }
}

/// Renders subtitles in a format. ASS uses the given style (default: [`default_ass_style`]) and script size.
pub fn subtitles(
    t: &Transcript,
    format: SubtitleFormat,
    style: Option<&SubtitleStyle>,
    size: (u32, u32),
) -> String {
    let style = style.cloned().unwrap_or_else(|| default_ass_style(size));
    match format {
        SubtitleFormat::Srt => fanout_transcribe::to_srt(t, &CueOptions::default()),
        SubtitleFormat::Vtt => fanout_transcribe::to_vtt(t, &CueOptions::default()),
        SubtitleFormat::Ass => fanout_transcribe::to_ass(t, &style, size.0, size.1),
    }
}

/// Writes subtitle files next to `out_base` (or into the cache) and returns their paths.
pub fn write_subtitles(
    ctx: &Ctx,
    t: &Transcript,
    stem: &str,
    formats: &[SubtitleFormat],
    out_dir: Option<&str>,
    style: Option<&SubtitleStyle>,
    size: (u32, u32),
) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for f in formats {
        let name = format!("{stem}.{}", f.ext());
        let target = match out_dir {
            Some(d) => ctx.output(
                Some(&Path::new(d).join(&name).to_string_lossy()),
                "subtitles",
                &name,
            )?,
            None => ctx.output(None, "subtitles", &name)?,
        };
        std::fs::write(&target, subtitles(t, *f, style, size))?;
        paths.push(target);
    }
    Ok(paths)
}

pub fn plain_text(t: &Transcript) -> String {
    t.segments
        .iter()
        .map(|s| s.text.trim())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn cut_suggestions(t: &Transcript, soft: bool) -> Result<Value> {
    let opts = CutOptions {
        soft_fillers: soft,
        ..Default::default()
    };
    let cuts = fanout_transcribe::suggest_cuts(t, &opts);
    let removable: u64 = cuts
        .iter()
        .map(|c| c.end_ms.saturating_sub(c.start_ms))
        .sum();
    Ok(json!({ "count": cuts.len(), "removable_ms": removable, "cuts": cuts }))
}

// ---------------------------------------------------------------------------------------------
// Local LLM
// ---------------------------------------------------------------------------------------------

pub fn parse_platform(s: &str) -> Result<fanout_localai::Platform> {
    serde_json::from_value(json!(s.to_ascii_lowercase())).map_err(|_| {
        Error::invalid(format!(
            "Unbekannte Plattform „{s}“ – youtube, tiktok oder instagram."
        ))
    })
}

fn timed(t: &Transcript) -> Vec<fanout_localai::TimedText> {
    t.segments
        .iter()
        .map(|s| fanout_localai::TimedText {
            start_ms: s.start_ms,
            end_ms: s.end_ms,
            text: s.text.trim().to_owned(),
        })
        .collect()
}

pub async fn ai_caption(
    ctx: &Ctx,
    platform: &str,
    content: String,
    topic: Option<String>,
    brand_voice: Option<String>,
    hashtags: Option<usize>,
) -> Result<Value> {
    let ai = ctx.localai()?;
    let req = fanout_localai::CaptionRequest {
        content,
        topic,
        brand_voice,
        hashtags,
    };
    let c = ai.caption(parse_platform(platform)?, &req).await?;
    let full = c.full_text();
    let mut v = to_value(&c)?;
    v["full_text"] = json!(full);
    Ok(v)
}

pub async fn ai_chapters(ctx: &Ctx, t: &Transcript) -> Result<Value> {
    let ai = ctx.localai()?;
    let chapters = ai.chapters(&timed(t)).await?;
    Ok(chapters_json(
        &chapters,
        t.segments.last().map(|s| s.end_ms).unwrap_or(0),
    ))
}

/// Chapters plus YouTube's rules check: `valid` and, when not, the `issue` (instead of a serialised `Result`,
/// which came out as `{"Ok": null}`).
pub fn chapters_json(chapters: &[fanout_localai::Chapter], duration_ms: u64) -> Value {
    let check = fanout_localai::validate_chapters(chapters, duration_ms);
    json!({
        "chapters": chapters,
        "youtube_text": fanout_localai::format_chapters(chapters),
        "valid": check.is_ok(),
        "issue": check.err(),
    })
}

pub async fn ai_highlights(
    ctx: &Ctx,
    t: &Transcript,
    media: Option<&Path>,
    count: usize,
) -> Result<Value> {
    let energy = match media {
        Some(p) => {
            let ff = ctx.ffmpeg().await?;
            let pcm =
                analysis::decode_mono(&ff, p, analysis::ANALYSIS_SAMPLE_RATE, None, None).await?;
            Some(analysis::energy_envelope(&pcm, 100))
        }
        None => None,
    };
    let segments: Vec<fanout_localai::HighlightSegment> = t
        .segments
        .iter()
        .map(|s| fanout_localai::HighlightSegment {
            start_ms: s.start_ms,
            end_ms: s.end_ms,
            text: s.text.trim().to_owned(),
            energy: energy
                .as_ref()
                .map(|e| e.mean(s.start_ms, s.end_ms))
                .unwrap_or(0.5),
        })
        .collect();
    let opts = fanout_localai::HighlightOptions {
        count: count.clamp(1, 20),
        ..Default::default()
    };
    let ai = ctx.localai()?;
    to_value(&ai.highlights(&segments, &opts).await?)
}

// ---------------------------------------------------------------------------------------------
// Music (fanout-synth)
// ---------------------------------------------------------------------------------------------

/// A song from JSON/text source, a JSON value, or a file path.
/// Whether `s` names a synth preset. Pure string check – no filesystem access.
pub fn is_preset_id(s: &str) -> bool {
    fanout_synth::presets::list()
        .iter()
        .any(|p| p.id == s.trim())
}

/// Inline JSON (`[…]`/`{…}`) as is, otherwise the contents of a file checked by `ctx.input` (policy and
/// local-path checks happen before the filesystem is touched).
pub fn inline_or_file(ctx: &Ctx, s: &str) -> Result<String> {
    let t = s.trim_start();
    if t.starts_with('[') || t.starts_with('{') {
        Ok(s.to_owned())
    } else {
        Ok(std::fs::read_to_string(ctx.input(s)?)?)
    }
}

pub fn load_song(ctx: &Ctx, song: &Value) -> Result<fanout_synth::Song> {
    let src = match song {
        Value::String(s) => {
            let t = s.trim_start();
            let looks_inline = t.starts_with('{') || t.starts_with("song") || t.contains('\n');
            // Never touch the filesystem with the raw string (a UNC path would open an SMB connection and
            // leak NTLM credentials): preset ids first, files only through `ctx.input`.
            if looks_inline {
                s.clone()
            } else if is_preset_id(s) {
                // A preset id, as `fanout synth render <preset>` accepts (MCP agents said "lofi_chill" and got
                // "Datei nicht gefunden").
                return synth_instantiate(s.trim(), &fanout_synth::PresetParams::default());
            } else {
                std::fs::read_to_string(ctx.input(s)?)?
            }
        }
        Value::Object(_) => serde_json::to_string(song)?,
        _ => {
            return Err(Error::invalid(
                "song muss ein Song-Objekt, Song-Text oder ein Dateipfad sein.",
            ));
        }
    };
    Ok(fanout_synth::Song::parse(&src)?)
}

pub fn synth_presets() -> Result<Value> {
    to_value(&fanout_synth::presets::list())
}

pub fn synth_instantiate(
    preset: &str,
    params: &fanout_synth::PresetParams,
) -> Result<fanout_synth::Song> {
    Ok(fanout_synth::presets::instantiate(preset, params)?)
}

#[derive(Debug, Clone, Default)]
pub struct SynthRenderArgs {
    pub seconds: Option<f64>,
    pub stems: bool,
    pub bit_depth: fanout_synth::BitDepth,
}

pub fn synth_render(
    ctx: &Ctx,
    song: &fanout_synth::Song,
    output: Option<&str>,
    args: &SynthRenderArgs,
    mut progress: impl FnMut(f32),
) -> Result<Value> {
    let song = match args.seconds {
        Some(s) => fanout_synth::fit_length(song, s)?,
        None => song.clone(),
    };
    let stem = if song.title.trim().is_empty() {
        "musik".to_owned()
    } else {
        sanitize(&song.title)
    };
    let name = format!("{stem}-{}.wav", chrono::Utc::now().format("%Y%m%d-%H%M%S"));
    let out = ctx.output(output, "music", &name)?;
    // Every stem path goes through the same policy/exists check, before anything is rendered.
    let mut stem_paths: Vec<(String, PathBuf)> = Vec::new();
    if args.stems {
        let names = song
            .tracks
            .iter()
            .map(|t| t.name.clone())
            .chain(["fx_returns".to_owned()]);
        for n in names {
            let candidate = out.with_file_name(format!("{}-{}.wav", file_stem(&out), sanitize(&n)));
            let checked = ctx.output(Some(&candidate.to_string_lossy()), "music", "")?;
            if stem_paths.iter().any(|(_, p)| p == &checked) {
                return Err(Error::invalid(format!(
                    "Zwei Spuren ergeben denselben Dateinamen ({}).",
                    checked.display()
                )));
            }
            stem_paths.push((n, checked));
        }
    }
    let opts = fanout_synth::RenderOptions {
        stems: args.stems,
        ..Default::default()
    };
    let r = fanout_synth::render_with(&song, &opts, &mut |p| {
        progress(p);
        true
    })?;
    r.mix.write_wav(&out, args.bit_depth)?;
    let mut stems = Vec::new();
    for s in &r.stems {
        // Only paths validated above are written.
        let Some((_, p)) = stem_paths.iter().find(|(n, _)| n == &s.name) else {
            continue;
        };
        s.pcm.write_wav(p, args.bit_depth)?;
        stems.push(json!({ "name": s.name, "path": config::display(p) }));
    }
    Ok(json!({
        "path": config::display(&out),
        "duration_ms": r.mix.duration_ms(),
        "lufs": r.lufs,
        "peak_db": r.peak_db,
        "stems": stems,
        "grid": r.grid,
    }))
}

pub fn synth_sfx(
    ctx: &Ctx,
    markers: &[fanout_synth::SfxMarker],
    duration_ms: Option<f64>,
    seed: u64,
    output: Option<&str>,
) -> Result<Value> {
    if markers.is_empty() {
        return Err(Error::invalid("Mindestens ein Marker nötig."));
    }
    let pcm = fanout_synth::render_sfx(markers, duration_ms, seed);
    let name = format!("sfx-{}.wav", chrono::Utc::now().format("%Y%m%d-%H%M%S"));
    let out = ctx.output(output, "music", &name)?;
    pcm.write_wav(&out, fanout_synth::BitDepth::Pcm24)?;
    Ok(
        json!({ "path": config::display(&out), "duration_ms": pcm.duration_ms(), "markers": markers.len() }),
    )
}

fn sanitize(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let out = out.trim_matches('-').to_owned();
    if out.is_empty() {
        "datei".into()
    } else {
        out.chars().take(40).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricted_ctx_rejects_paths_outside_allowed_folders() {
        let allowed = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        // SAFETY: tests in this module run sequentially on their own env var; the cache override only
        // affects where results are written.
        unsafe { std::env::set_var("FANOUT_CACHE_DIR", cache.path()) };
        let inside = allowed.path().join("clip.mp4");
        let outside = other.path().join("secret.mp4");
        std::fs::write(&inside, b"x").unwrap();
        std::fs::write(&outside, b"x").unwrap();
        let mut settings = Settings::default();
        settings.allow_folder(allowed.path()).unwrap();
        let ctx = Ctx::restricted(settings).unwrap();
        assert!(ctx.input(&inside.to_string_lossy()).is_ok());
        let err = ctx.input(&outside.to_string_lossy()).unwrap_err();
        assert_eq!(err.code, "path_not_allowed");
        assert!(err.hint.unwrap().contains("allow-folder"));
        assert_eq!(ctx.input("http://x/y.mp4").unwrap_err().code, "unsafe_path");
        // Outputs: allowed folder ok, existing file refused, other folder refused, default in cache.
        assert!(
            ctx.output(
                Some(&allowed.path().join("new.mp4").to_string_lossy()),
                "x",
                "y"
            )
            .is_ok()
        );
        assert_eq!(
            ctx.output(Some(&inside.to_string_lossy()), "x", "y")
                .unwrap_err()
                .code,
            "exists"
        );
        assert_eq!(
            ctx.output(
                Some(&other.path().join("o.mp4").to_string_lossy()),
                "x",
                "y"
            )
            .unwrap_err()
            .code,
            "path_not_allowed"
        );
        let def = ctx.output(None, "renders", "a.mp4").unwrap();
        assert!(def.starts_with(cache.path()));
        // No folder allowed at all: still restricted (only the cache).
        let none = Ctx::restricted(Settings::default()).unwrap();
        assert_eq!(
            none.input(&inside.to_string_lossy()).unwrap_err().code,
            "path_not_allowed"
        );
    }

    #[test]
    fn stems_never_overwrite_or_escape() {
        let allowed = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        settings.allow_folder(allowed.path()).unwrap();
        let song = synth_instantiate(
            "techno_minimal",
            &fanout_synth::PresetParams {
                seconds: Some(2.0),
                ..Default::default()
            },
        )
        .unwrap();
        let out = allowed.path().join("m.wav");
        // A file where a stem would go: nothing may be rendered or written.
        let victim = allowed
            .path()
            .join(format!("m-{}.wav", sanitize(&song.tracks[0].name)));
        std::fs::write(&victim, b"keep").unwrap();
        let args = SynthRenderArgs {
            stems: true,
            ..Default::default()
        };
        let ctx = Ctx::restricted(settings.clone()).unwrap();
        let err =
            synth_render(&ctx, &song, Some(&out.to_string_lossy()), &args, |_| {}).unwrap_err();
        assert_eq!(err.code, "exists");
        assert!(!out.exists());
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
        // Trusted CLI: same refusal without --force, overwrite with it.
        let mut cli = Ctx::trusted(settings);
        assert_eq!(
            synth_render(&cli, &song, Some(&out.to_string_lossy()), &args, |_| {})
                .unwrap_err()
                .code,
            "exists"
        );
        cli.force = true;
        let v = synth_render(&cli, &song, Some(&out.to_string_lossy()), &args, |_| {}).unwrap();
        assert!(out.is_file());
        assert!(!v["stems"].as_array().unwrap().is_empty());
        assert_ne!(std::fs::read(&victim).unwrap(), b"keep");
    }

    /// Regression: `transcribe --ass` (help: "ASS mit Karaoke-Stil") wrote plain cues without any karaoke
    /// tags, always for a 1080×1920 script – on landscape video short lines in a portrait layout.
    #[test]
    fn default_ass_is_karaoke_and_follows_the_video() {
        let t = Transcript {
            language: "de".into(),
            segments: vec![fanout_transcribe::Segment {
                start_ms: 0,
                end_ms: 1000,
                text: "Hallo Welt".into(),
                words: vec![
                    fanout_transcribe::Word {
                        start_ms: 0,
                        end_ms: 400,
                        text: "Hallo".into(),
                        prob: 1.0,
                    },
                    fanout_transcribe::Word {
                        start_ms: 500,
                        end_ms: 1000,
                        text: "Welt".into(),
                        prob: 1.0,
                    },
                ],
            }],
        };
        let land = subtitles(&t, SubtitleFormat::Ass, None, (1920, 1080));
        assert!(land.contains("PlayResX: 1920") && land.contains("PlayResY: 1080"));
        let portrait = subtitles(&t, SubtitleFormat::Ass, None, (1080, 1920));
        assert!(portrait.contains("PlayResY: 1920"));
        // Word highlighting: one event per word.
        assert_eq!(portrait.matches("Dialogue:").count(), 2, "{portrait}");
        assert!(
            default_ass_style((1920, 1080)).font_size < default_ass_style((1080, 1920)).font_size
        );
    }

    /// Regression: `ai chapters --json` printed `"issues": {"Ok": null}`.
    #[test]
    fn chapters_json_reports_validity() {
        let ch = |s: u64, t: &str| fanout_localai::Chapter {
            start_ms: s,
            title: t.into(),
        };
        let ok = chapters_json(&[ch(0, "A"), ch(11_000, "B"), ch(21_000, "C")], 47_000);
        assert_eq!(ok["valid"], true);
        assert!(ok["issue"].is_null());
        assert!(ok.get("issues").is_none());
        let bad = chapters_json(&[ch(0, "A"), ch(11_000, "B")], 47_000);
        assert_eq!(bad["valid"], false);
        assert_eq!(bad["issue"], "TooFew");
    }

    #[test]
    fn parses_presets_platforms_formats() {
        assert!(parse_preset("Shorts").is_ok());
        assert!(parse_preset("vhs").is_err());
        assert!(parse_platform("tiktok").is_ok());
        assert!(SubtitleFormat::parse("ASS").is_ok());
        assert_eq!(sanitize("Night drive!"), "night-drive");
    }

    #[test]
    fn synth_presets_and_song_parsing() {
        let list = synth_presets().unwrap();
        assert!(list.as_array().unwrap().len() >= 5);
        let ctx = Ctx::trusted(Settings::default());
        let song = synth_instantiate(
            "lofi_chill",
            &fanout_synth::PresetParams {
                seconds: Some(8.0),
                ..Default::default()
            },
        )
        .unwrap();
        let again = load_song(&ctx, &Value::String(song.to_json())).unwrap();
        assert_eq!(again.bpm, song.bpm);
        // Regression: a preset id (as the CLI accepts) was looked up as a file over MCP.
        let preset = load_song(&ctx, &json!("lofi_chill")).unwrap();
        assert_eq!(
            preset,
            synth_instantiate("lofi_chill", &fanout_synth::PresetParams::default()).unwrap()
        );
        let restricted = Ctx::restricted(Settings::default()).unwrap();
        assert!(load_song(&restricted, &json!("house")).is_ok());
        assert!(load_song(&restricted, &json!("no_such_preset")).is_err());
    }

    /// Security regression: song/marker arguments were probed with `Path::is_file()` before any
    /// validation, so a UNC string made Windows open an SMB connection (NTLM leak). They are now refused
    /// by the path check without touching the filesystem.
    #[test]
    fn unc_song_and_marker_arguments_are_refused_before_any_io() {
        for ctx in [
            Ctx::trusted(Settings::default()),
            Ctx::restricted(Settings::default()).unwrap(),
        ] {
            for unc in [
                r"\\203.0.113.9\share\song.json",
                "//203.0.113.9/share/x",
                r"\\?\UNC\h\s\x",
            ] {
                assert!(!is_preset_id(unc));
                let e = load_song(&ctx, &json!(unc)).unwrap_err();
                assert_eq!(e.code, "unsafe_path", "{unc}");
                let e = inline_or_file(&ctx, unc).unwrap_err();
                assert_eq!(e.code, "unsafe_path", "{unc}");
            }
            assert!(inline_or_file(&ctx, r#"[{"at_ms":1,"kind":"whoosh"}]"#).is_ok());
        }
    }
}
