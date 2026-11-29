//! The Project (edit decision list) shared by Studio, Hub (`posts.project`) and CLI.
//!
//! JSON uses snake_case field names and `snake_case` enum tags. It is mirrored by hand in
//! `apps/studio/src/lib/project.ts`; keep both in sync. Times are integer milliseconds, positions and
//! sizes inside the frame are normalised to `0.0..=1.0` (relative to the canvas or source frame).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Current schema version.
pub const PROJECT_VERSION: u32 = 1;

pub const MIN_SPEED: f64 = 0.25;
pub const MAX_SPEED: f64 = 4.0;
pub const MAX_ZOOM: f64 = 5.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub canvas: Canvas,
    /// Derived from the timeline; recomputed by [`Project::derive`]. Readers must not trust it.
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub video: Vec<Clip>,
    #[serde(default)]
    pub overlays: Vec<Overlay>,
    #[serde(default)]
    pub audio: Vec<AudioTrack>,
    #[serde(default)]
    pub subtitles: Option<Subtitles>,
    #[serde(default)]
    pub intro: Option<ClipRef>,
    #[serde(default)]
    pub outro: Option<ClipRef>,
    #[serde(default)]
    pub watermark: Option<Watermark>,
    #[serde(default)]
    pub audio_fx: AudioFx,
    #[serde(default)]
    pub markers: Vec<Marker>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

/// Where media comes from. Only `path` can be rendered; the caller resolves `asset`/`media` ids to
/// local files first (see [`Project::resolve_sources`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MediaSource {
    /// Local file path.
    Path { path: String },
    /// Hub asset library id.
    Asset { id: String },
    /// Hub media id (an already uploaded file).
    Media { id: String },
}

impl MediaSource {
    pub fn path(p: impl Into<String>) -> MediaSource {
        MediaSource::Path { path: p.into() }
    }

    pub fn local_path(&self) -> Option<&str> {
        match self {
            MediaSource::Path { path } => Some(path),
            _ => None,
        }
    }

    fn describe(&self) -> String {
        match self {
            MediaSource::Path { path } => path.clone(),
            MediaSource::Asset { id } => format!("asset:{id}"),
            MediaSource::Media { id } => format!("media:{id}"),
        }
    }
}

/// Crop window in normalised source coordinates (`x + w <= 1`, `y + h <= 1`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CropKeyframe {
    /// Source time in ms (same clock as `Clip::in_ms`).
    pub at_ms: u64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Zoom factor (1 = none) around a normalised centre of the (cropped) frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ZoomKeyframe {
    /// Source time in ms (same clock as `Clip::in_ms`).
    pub at_ms: u64,
    pub scale: f64,
    #[serde(default = "half")]
    pub center_x: f64,
    #[serde(default = "half")]
    pub center_y: f64,
    /// Easing from the previous keyframe into this one.
    #[serde(default)]
    pub easing: Easing,
}

fn half() -> f64 {
    0.5
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    Linear,
    #[default]
    Smooth,
    /// Jump at the keyframe (punch-in / jump-cut zoom).
    Hold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    #[default]
    Cut,
    Crossfade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    #[serde(default)]
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// Stable id for the UI (any unique string).
    #[serde(default)]
    pub id: String,
    pub source: MediaSource,
    pub in_ms: u64,
    pub out_ms: u64,
    #[serde(default = "one")]
    pub speed: f64,
    /// Reframe crop. Empty = fill the canvas (centre crop). Window size must be constant.
    #[serde(default)]
    pub crop: Vec<CropKeyframe>,
    #[serde(default)]
    pub zoom: Vec<ZoomKeyframe>,
    /// Linear gain of the clip's own audio (1 = unchanged, 0 = muted).
    #[serde(default = "one_f32")]
    pub volume: f32,
    /// Transition from the previous clip into this one (ignored on the first clip).
    #[serde(default)]
    pub transition_in: Option<Transition>,
}

fn one() -> f64 {
    1.0
}
fn one_f32() -> f32 {
    1.0
}

impl Clip {
    /// Length on the output timeline (after speed), before transitions overlap it.
    pub fn timeline_ms(&self) -> u64 {
        if self.out_ms <= self.in_ms || self.speed <= 0.0 {
            return 0;
        }
        ((self.out_ms - self.in_ms) as f64 / self.speed).round() as u64
    }
}

/// Intro or outro: a whole file or a range of it, joined with a hard cut.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipRef {
    pub source: MediaSource,
    #[serde(default)]
    pub in_ms: u64,
    /// `None` = until the end of the file (the renderer probes the length).
    #[serde(default)]
    pub out_ms: Option<u64>,
}

/// Rectangle in normalised canvas coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const FULL: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    };

    pub fn is_full(&self) -> bool {
        self.x <= 0.0 && self.y <= 0.0 && self.x + self.w >= 1.0 && self.y + self.h >= 1.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayKind {
    Image,
    Video,
    Text,
    /// B-roll: video shown picture-in-picture, or as a full-frame cutaway when `rect` covers the canvas.
    Broll,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub text: String,
    /// Font size in px at canvas resolution.
    #[serde(default = "default_font_size")]
    pub font_size: u32,
    /// `#RRGGBB` or `#RRGGBBAA`.
    #[serde(default = "default_text_color")]
    pub color: String,
    /// Optional font file path; otherwise the platform default font.
    #[serde(default)]
    pub font_file: Option<String>,
    /// Background box colour (`#RRGGBBAA`), none if absent.
    #[serde(default)]
    pub box_color: Option<String>,
    #[serde(default)]
    pub align: TextAlign,
}

fn default_font_size() -> u32 {
    64
}
fn default_text_color() -> String {
    "#FFFFFF".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Overlay {
    #[serde(default)]
    pub id: String,
    pub kind: OverlayKind,
    /// Required for image/video/broll, unused for text.
    #[serde(default)]
    pub source: Option<MediaSource>,
    /// Timeline window.
    pub start_ms: u64,
    pub end_ms: u64,
    /// Offset into a video source.
    #[serde(default)]
    pub in_ms: u64,
    #[serde(default = "full_rect")]
    pub rect: Rect,
    #[serde(default = "one_f32")]
    pub opacity: f32,
    #[serde(default)]
    pub text: Option<TextStyle>,
    #[serde(default)]
    pub fade_ms: u64,
    /// Slow zoom and pan across a still image (B-roll/video overlays with an image source only).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ken_burns: bool,
}

fn full_rect() -> Rect {
    Rect::FULL
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioRole {
    #[default]
    Music,
    /// Narration / voice-over: keys the ducking like the clips' own audio.
    Voice,
    Sfx,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioTrack {
    #[serde(default)]
    pub id: String,
    pub source: MediaSource,
    #[serde(default)]
    pub role: AudioRole,
    /// Timeline position.
    pub start_ms: u64,
    #[serde(default)]
    pub in_ms: u64,
    pub out_ms: u64,
    #[serde(default)]
    pub gain_db: f32,
    /// Duck under speech (clip audio + voice tracks).
    #[serde(default)]
    pub duck: bool,
    #[serde(default)]
    pub fade_in_ms: u64,
    #[serde(default)]
    pub fade_out_ms: u64,
}

impl AudioTrack {
    pub fn length_ms(&self) -> u64 {
        self.out_ms.saturating_sub(self.in_ms)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    #[serde(default)]
    pub words: Vec<Word>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitlePosition {
    Top,
    Center,
    #[default]
    Bottom,
}

/// Styling consumed by the ASS writer in `crates/transcribe`; the renderer only burns the ASS file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubtitleStyle {
    #[serde(default = "default_font")]
    pub font: String,
    #[serde(default = "default_sub_size")]
    pub font_size: u32,
    #[serde(default = "default_text_color")]
    pub primary_color: String,
    /// Highlight colour of the active word (karaoke).
    #[serde(default = "default_highlight")]
    pub highlight_color: String,
    #[serde(default = "default_outline")]
    pub outline_color: String,
    #[serde(default = "default_outline_width")]
    pub outline_width: f32,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub uppercase: bool,
    #[serde(default)]
    pub karaoke: bool,
    #[serde(default)]
    pub position: SubtitlePosition,
    /// Vertical margin as fraction of canvas height.
    #[serde(default = "default_margin")]
    pub margin_v: f64,
    #[serde(default = "default_words_per_line")]
    pub max_words_per_line: u32,
    /// Line length limit used by the ASS/SRT writer (characters).
    #[serde(default = "default_chars_per_line")]
    pub max_chars_per_line: u32,
    #[serde(default = "default_max_lines")]
    pub max_lines: u32,
    /// Drop shadow distance in px (0 = none).
    #[serde(default)]
    pub shadow: f32,
    /// Shadow / box colour (`#RRGGBB[AA]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_color: Option<String>,
    /// Opaque box in `back_color` behind each line instead of an outline.
    #[serde(default)]
    pub background_box: bool,
    /// Word animation; overrides `karaoke` when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub karaoke_mode: Option<KaraokeMode>,
    /// Font file (asset library or a picked file); `font` is then its family name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_source: Option<MediaSource>,
}

/// Word animation of burned-in subtitles (see `crates/transcribe`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KaraokeMode {
    #[default]
    None,
    Karaoke,
    WordHighlight,
    WordPop,
}

fn default_font() -> String {
    "Arial".into()
}
fn default_sub_size() -> u32 {
    72
}
fn default_highlight() -> String {
    "#FFD400".into()
}
fn default_outline() -> String {
    "#000000".into()
}
fn default_outline_width() -> f32 {
    4.0
}
fn default_margin() -> f64 {
    0.12
}
fn default_words_per_line() -> u32 {
    4
}
fn default_chars_per_line() -> u32 {
    24
}
fn default_max_lines() -> u32 {
    2
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        SubtitleStyle {
            font: default_font(),
            font_size: default_sub_size(),
            primary_color: default_text_color(),
            highlight_color: default_highlight(),
            outline_color: default_outline(),
            outline_width: default_outline_width(),
            bold: false,
            uppercase: false,
            karaoke: false,
            position: SubtitlePosition::Bottom,
            margin_v: default_margin(),
            max_words_per_line: default_words_per_line(),
            max_chars_per_line: default_chars_per_line(),
            max_lines: default_max_lines(),
            shadow: 0.0,
            back_color: None,
            background_box: false,
            karaoke_mode: None,
            font_source: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Subtitles {
    #[serde(default)]
    pub cues: Vec<Cue>,
    #[serde(default)]
    pub style: SubtitleStyle,
    #[serde(default)]
    pub burn_in: bool,
    /// Per encoding preset (`youtube`, `shorts`, `tiktok`, `reels`): burn in or not. Missing presets follow
    /// `burn_in`, except YouTube long-form, which gets the cues as a caption track instead.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub burn_in_presets: BTreeMap<String, bool>,
    /// Spoken language (ISO 639-1) of the cues.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Attach the cues as a caption track to YouTube uploads (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub youtube_captions: Option<bool>,
}

impl Subtitles {
    /// Whether the cues are burned into a render with the given preset.
    pub fn burn_in_for(&self, preset: &str) -> bool {
        !self.cues.is_empty()
            && self
                .burn_in_presets
                .get(preset)
                .copied()
                .unwrap_or(self.burn_in && preset != "youtube")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
    Center,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Watermark {
    pub source: MediaSource,
    #[serde(default)]
    pub position: Corner,
    #[serde(default = "default_wm_opacity")]
    pub opacity: f32,
    /// Width as fraction of the canvas width.
    #[serde(default = "default_wm_size")]
    pub size: f64,
    /// Margin as fraction of the canvas width.
    #[serde(default = "default_wm_margin")]
    pub margin: f64,
}

fn default_wm_opacity() -> f32 {
    0.8
}
fn default_wm_size() -> f64 {
    0.15
}
fn default_wm_margin() -> f64 {
    0.03
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioFx {
    /// Target integrated loudness; `null` disables normalisation.
    #[serde(default = "default_lufs")]
    pub loudness_lufs: Option<f32>,
    #[serde(default)]
    pub denoise: bool,
    #[serde(default)]
    pub dereverb: bool,
}

fn default_lufs() -> Option<f32> {
    Some(-14.0)
}

impl Default for AudioFx {
    fn default() -> Self {
        AudioFx {
            loudness_lufs: default_lufs(),
            denoise: false,
            dereverb: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkerKind {
    Beat,
    CutSuggestion,
    Filler,
    Silence,
    Highlight,
}

/// Review state of a marker suggested by analysis or AI (the editor shows accept/reject).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkerStatus {
    #[default]
    Pending,
    Accepted,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    /// Stable id for the editor (accept/reject, delete); empty for markers written by older tools.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Timeline time.
    pub at_ms: u64,
    pub kind: MarkerKind,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub score: Option<f32>,
    #[serde(default)]
    pub status: MarkerStatus,
    /// Who suggested it (e.g. `analysis`, `transcript`, `ai`), free text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// One validation problem; `path` is a JSON-pointer-like location such as `video[2].crop[0]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidationError {
    pub path: String,
    #[serde(flatten)]
    pub kind: ValidationErrorKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ValidationErrorKind {
    UnsupportedVersion {
        found: u32,
        supported: u32,
    },
    InvalidCanvas,
    InvalidFps,
    EmptyTimeline,
    InvalidRange {
        start_ms: u64,
        end_ms: u64,
    },
    InvalidSpeed {
        speed: f64,
    },
    KeyframesNotSorted,
    KeyframeOutsideClip {
        at_ms: u64,
    },
    InvalidCrop,
    CropSizeChanges,
    InvalidZoom {
        scale: f64,
    },
    InvalidRect,
    InvalidOpacity,
    InvalidVolume,
    MissingSource,
    MissingText,
    InvalidColor {
        value: String,
    },
    TransitionTooLong {
        duration_ms: u64,
        max_ms: u64,
    },
    FadesTooLong,
    InvalidLoudness {
        lufs: f32,
    },
    InvalidWatermarkSize,
    OutsideTimeline {
        end_ms: u64,
        timeline_ms: u64,
    },
    /// A path that is not a plain local file (URL/protocol, leading `-`, control characters).
    UnsafePath {
        reason: String,
    },
    /// Range starts at or after the end of the source (checked by the renderer after probing).
    OutsideSource {
        in_ms: u64,
        duration_ms: u64,
    },
}

/// Parses `#RRGGBB` / `#RRGGBBAA` into `(r, g, b, a)`.
pub fn parse_color(s: &str) -> Option<(u8, u8, u8, u8)> {
    let h = s.strip_prefix('#')?;
    if !(h.len() == 6 || h.len() == 8) || !h.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    let a = if h.len() == 8 { byte(6)? } else { 255 };
    Some((byte(0)?, byte(2)?, byte(4)?, a))
}

fn in_unit(v: f64) -> bool {
    v.is_finite() && (0.0..=1.0).contains(&v)
}

struct Errors(Vec<ValidationError>);

impl Errors {
    fn push(&mut self, path: impl Into<String>, kind: ValidationErrorKind) {
        self.0.push(ValidationError {
            path: path.into(),
            kind,
        });
    }
}

impl Project {
    /// Empty project for a canvas.
    pub fn new(width: u32, height: u32, fps: f64) -> Project {
        Project {
            version: PROJECT_VERSION,
            canvas: Canvas { width, height, fps },
            duration_ms: 0,
            video: Vec::new(),
            overlays: Vec::new(),
            audio: Vec::new(),
            subtitles: None,
            intro: None,
            outro: None,
            watermark: None,
            audio_fx: AudioFx::default(),
            markers: Vec::new(),
        }
    }

    pub fn from_json(json: &str) -> Result<Project, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("project serialises")
    }

    /// Length of the main timeline (clips with transitions), excluding intro/outro.
    pub fn timeline_ms(&self) -> u64 {
        let mut total = 0u64;
        for (i, c) in self.video.iter().enumerate() {
            let len = c.timeline_ms();
            let overlap = if i == 0 { 0 } else { transition_overlap(c) };
            total = (total + len).saturating_sub(overlap.min(len));
        }
        total
    }

    /// Recomputes `duration_ms`. Intro/outro with an open end count as zero here; the renderer knows
    /// their real length after probing.
    pub fn derive(&mut self) {
        let ref_len = |r: &Option<ClipRef>| {
            r.as_ref()
                .and_then(|r| r.out_ms.map(|o| o.saturating_sub(r.in_ms)))
                .unwrap_or(0)
        };
        self.duration_ms = ref_len(&self.intro) + self.timeline_ms() + ref_len(&self.outro);
    }

    /// Replaces every source with the result of `f` (used to turn asset/media ids into local paths).
    pub fn resolve_sources<E>(
        &mut self,
        mut f: impl FnMut(&MediaSource) -> Result<MediaSource, E>,
    ) -> Result<(), E> {
        for c in &mut self.video {
            c.source = f(&c.source)?;
        }
        for o in &mut self.overlays {
            if let Some(s) = &o.source {
                o.source = Some(f(s)?);
            }
        }
        for a in &mut self.audio {
            a.source = f(&a.source)?;
        }
        for r in [&mut self.intro, &mut self.outro].into_iter().flatten() {
            r.source = f(&r.source)?;
        }
        if let Some(w) = &mut self.watermark {
            w.source = f(&w.source)?;
        }
        Ok(())
    }

    /// Every distinct source in render order (for prefetch / resolve).
    pub fn sources(&self) -> Vec<&MediaSource> {
        let all = self
            .intro
            .iter()
            .map(|r| &r.source)
            .chain(self.video.iter().map(|c| &c.source))
            .chain(self.outro.iter().map(|r| &r.source))
            .chain(self.overlays.iter().filter_map(|o| o.source.as_ref()))
            .chain(self.audio.iter().map(|a| &a.source))
            .chain(self.watermark.iter().map(|w| &w.source));
        let mut out: Vec<&MediaSource> = Vec::new();
        for s in all {
            if !out.contains(&s) {
                out.push(s);
            }
        }
        out
    }

    /// Every local file path in the project with its location (`video[0].source`,
    /// `overlays[2].text.font_file`, …). Asset/media ids are not included.
    pub fn local_paths(&self) -> Vec<(String, &str)> {
        let mut sources: Vec<(String, &MediaSource)> = Vec::new();
        for (i, c) in self.video.iter().enumerate() {
            sources.push((format!("video[{i}].source"), &c.source));
        }
        for (name, r) in [("intro", &self.intro), ("outro", &self.outro)] {
            if let Some(r) = r {
                sources.push((format!("{name}.source"), &r.source));
            }
        }
        for (i, o) in self.overlays.iter().enumerate() {
            if let Some(s) = &o.source {
                sources.push((format!("overlays[{i}].source"), s));
            }
        }
        for (i, a) in self.audio.iter().enumerate() {
            sources.push((format!("audio[{i}].source"), &a.source));
        }
        if let Some(w) = &self.watermark {
            sources.push(("watermark.source".into(), &w.source));
        }
        let mut out: Vec<(String, &str)> = sources
            .into_iter()
            .filter_map(|(at, s)| s.local_path().map(|p| (at, p)))
            .collect();
        for (i, o) in self.overlays.iter().enumerate() {
            if let Some(font) = o.text.as_ref().and_then(|t| t.font_file.as_deref()) {
                out.push((format!("overlays[{i}].text.font_file"), font));
            }
        }
        out
    }

    /// Checks every local path against a [`SourcePolicy`](crate::paths::SourcePolicy). In
    /// restricted mode this touches the file system (canonicalisation).
    pub fn check_policy(
        &self,
        policy: &crate::paths::SourcePolicy,
    ) -> Result<(), Vec<ValidationError>> {
        let errors: Vec<ValidationError> = self
            .local_paths()
            .into_iter()
            .filter_map(|(at, p)| {
                policy.check(p).err().map(|problem| ValidationError {
                    path: at,
                    kind: ValidationErrorKind::UnsafePath {
                        reason: problem.code().to_string(),
                    },
                })
            })
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// Checks structural validity. Does not touch the file system.
    pub fn validate(&self) -> Result<(), Vec<ValidationError>> {
        use ValidationErrorKind as K;
        let mut e = Errors(Vec::new());
        if self.version != PROJECT_VERSION {
            e.push(
                "version",
                K::UnsupportedVersion {
                    found: self.version,
                    supported: PROJECT_VERSION,
                },
            );
        }
        let c = self.canvas;
        if c.width < 16
            || c.height < 16
            || c.width > 8192
            || c.height > 8192
            || c.width % 2 == 1
            || c.height % 2 == 1
        {
            e.push("canvas", K::InvalidCanvas);
        }
        if !(c.fps.is_finite() && c.fps >= 1.0 && c.fps <= 120.0) {
            e.push("canvas.fps", K::InvalidFps);
        }
        if self.video.is_empty() {
            e.push("video", K::EmptyTimeline);
        }

        let mut prev_len = 0u64;
        for (i, clip) in self.video.iter().enumerate() {
            let p = format!("video[{i}]");
            validate_source(&mut e, &format!("{p}.source"), &clip.source);
            if clip.out_ms <= clip.in_ms {
                e.push(
                    p.to_string(),
                    K::InvalidRange {
                        start_ms: clip.in_ms,
                        end_ms: clip.out_ms,
                    },
                );
            }
            if !(clip.speed.is_finite() && (MIN_SPEED..=MAX_SPEED).contains(&clip.speed)) {
                e.push(format!("{p}.speed"), K::InvalidSpeed { speed: clip.speed });
            }
            if !(clip.volume.is_finite() && (0.0..=4.0).contains(&clip.volume)) {
                e.push(format!("{p}.volume"), K::InvalidVolume);
            }
            validate_keyframe_times(
                &mut e,
                &format!("{p}.crop"),
                clip.crop.iter().map(|k| k.at_ms),
                clip,
            );
            for (j, k) in clip.crop.iter().enumerate() {
                let ok = [k.x, k.y, k.w, k.h].iter().all(|v| in_unit(*v))
                    && k.w > 0.01
                    && k.h > 0.01
                    && k.x + k.w <= 1.0 + 1e-6
                    && k.y + k.h <= 1.0 + 1e-6;
                if !ok {
                    e.push(format!("{p}.crop[{j}]"), K::InvalidCrop);
                }
            }
            if let Some(first) = clip.crop.first()
                && clip
                    .crop
                    .iter()
                    .any(|k| (k.w - first.w).abs() > 1e-4 || (k.h - first.h).abs() > 1e-4)
            {
                e.push(format!("{p}.crop"), K::CropSizeChanges);
            }
            validate_keyframe_times(
                &mut e,
                &format!("{p}.zoom"),
                clip.zoom.iter().map(|k| k.at_ms),
                clip,
            );
            for (j, k) in clip.zoom.iter().enumerate() {
                if !(k.scale.is_finite() && (1.0..=MAX_ZOOM).contains(&k.scale))
                    || !in_unit(k.center_x)
                    || !in_unit(k.center_y)
                {
                    e.push(format!("{p}.zoom[{j}]"), K::InvalidZoom { scale: k.scale });
                }
            }
            let len = clip.timeline_ms();
            if i > 0
                && let Some(t) = clip.transition_in
                && t.kind == TransitionKind::Crossfade
            {
                let max = len.min(prev_len) / 2;
                if t.duration_ms == 0 || t.duration_ms > max {
                    e.push(
                        format!("{p}.transition_in"),
                        K::TransitionTooLong {
                            duration_ms: t.duration_ms,
                            max_ms: max,
                        },
                    );
                }
            }
            prev_len = len;
        }

        for (name, r) in [("intro", &self.intro), ("outro", &self.outro)] {
            if let Some(r) = r {
                validate_source(&mut e, &format!("{name}.source"), &r.source);
                if let Some(out) = r.out_ms
                    && out <= r.in_ms
                {
                    e.push(
                        name,
                        K::InvalidRange {
                            start_ms: r.in_ms,
                            end_ms: out,
                        },
                    );
                }
            }
        }

        let timeline = self.timeline_ms();
        for (i, o) in self.overlays.iter().enumerate() {
            let p = format!("overlays[{i}]");
            if o.end_ms <= o.start_ms {
                e.push(
                    p.clone(),
                    K::InvalidRange {
                        start_ms: o.start_ms,
                        end_ms: o.end_ms,
                    },
                );
            } else if o.start_ms >= timeline && timeline > 0 {
                e.push(
                    p.clone(),
                    K::OutsideTimeline {
                        end_ms: o.end_ms,
                        timeline_ms: timeline,
                    },
                );
            }
            let r = o.rect;
            if ![r.x, r.y]
                .iter()
                .all(|v| v.is_finite() && (-1.0..=1.0).contains(v))
                || !(r.w.is_finite() && r.w > 0.0 && r.w <= 2.0)
                || !(r.h.is_finite() && r.h > 0.0 && r.h <= 2.0)
            {
                e.push(format!("{p}.rect"), K::InvalidRect);
            }
            if !(o.opacity.is_finite() && (0.0..=1.0).contains(&o.opacity)) {
                e.push(format!("{p}.opacity"), K::InvalidOpacity);
            }
            if o.fade_ms
                .checked_mul(2)
                .is_none_or(|f| f > o.end_ms.saturating_sub(o.start_ms))
            {
                e.push(format!("{p}.fade_ms"), K::FadesTooLong);
            }
            match o.kind {
                OverlayKind::Text => match &o.text {
                    Some(t) if !t.text.trim().is_empty() => {
                        if let Some(font) = &t.font_file {
                            validate_local_path(&mut e, &format!("{p}.text.font_file"), font);
                        }
                        for (field, col) in [
                            ("color", Some(&t.color)),
                            ("box_color", t.box_color.as_ref()),
                        ] {
                            if let Some(col) = col
                                && parse_color(col).is_none()
                            {
                                e.push(
                                    format!("{p}.text.{field}"),
                                    K::InvalidColor { value: col.clone() },
                                );
                            }
                        }
                    }
                    _ => e.push(format!("{p}.text"), K::MissingText),
                },
                _ => match &o.source {
                    Some(s) => validate_source(&mut e, &format!("{p}.source"), s),
                    None => e.push(format!("{p}.source"), K::MissingSource),
                },
            }
        }

        for (i, a) in self.audio.iter().enumerate() {
            let p = format!("audio[{i}]");
            validate_source(&mut e, &format!("{p}.source"), &a.source);
            if a.out_ms <= a.in_ms {
                e.push(
                    p.clone(),
                    K::InvalidRange {
                        start_ms: a.in_ms,
                        end_ms: a.out_ms,
                    },
                );
            }
            if !(a.gain_db.is_finite() && (-60.0..=24.0).contains(&a.gain_db)) {
                e.push(format!("{p}.gain_db"), K::InvalidVolume);
            }
            if a.fade_in_ms
                .checked_add(a.fade_out_ms)
                .is_none_or(|f| f > a.length_ms())
            {
                e.push(p.clone(), K::FadesTooLong);
            }
        }

        if let Some(w) = &self.watermark {
            validate_source(&mut e, "watermark.source", &w.source);
            if !(w.opacity.is_finite() && (0.0..=1.0).contains(&w.opacity)) {
                e.push("watermark.opacity", K::InvalidOpacity);
            }
            if !(w.size.is_finite() && w.size > 0.0 && w.size <= 1.0) || !in_unit(w.margin) {
                e.push("watermark.size", K::InvalidWatermarkSize);
            }
        }

        if let Some(l) = self.audio_fx.loudness_lufs
            && !(l.is_finite() && (-40.0..=-5.0).contains(&l))
        {
            e.push("audio_fx.loudness_lufs", K::InvalidLoudness { lufs: l });
        }

        if let Some(s) = &self.subtitles {
            for (i, c) in s.cues.iter().enumerate() {
                if c.end_ms <= c.start_ms {
                    e.push(
                        format!("subtitles.cues[{i}]"),
                        K::InvalidRange {
                            start_ms: c.start_ms,
                            end_ms: c.end_ms,
                        },
                    );
                }
            }
        }

        if e.0.is_empty() { Ok(()) } else { Err(e.0) }
    }
}

pub(crate) fn transition_overlap(c: &Clip) -> u64 {
    match c.transition_in {
        Some(Transition {
            kind: TransitionKind::Crossfade,
            duration_ms,
        }) => duration_ms,
        _ => 0,
    }
}

fn validate_source(e: &mut Errors, path: &str, s: &MediaSource) {
    match s {
        MediaSource::Path { path: p } => validate_local_path(e, path, p),
        MediaSource::Asset { id } | MediaSource::Media { id } => {
            if id.trim().is_empty() {
                e.push(path, ValidationErrorKind::MissingSource);
            }
        }
    }
}

fn validate_local_path(e: &mut Errors, path: &str, value: &str) {
    use crate::paths::PathProblem;
    match crate::paths::check_local_path(value) {
        Ok(()) => {}
        Err(PathProblem::Empty) => e.push(path, ValidationErrorKind::MissingSource),
        Err(problem) => e.push(
            path,
            ValidationErrorKind::UnsafePath {
                reason: problem.code().to_string(),
            },
        ),
    }
}

fn validate_keyframe_times(
    e: &mut Errors,
    path: &str,
    times: impl Iterator<Item = u64>,
    clip: &Clip,
) {
    let mut last = None;
    for (j, t) in times.enumerate() {
        if last.is_some_and(|l| t < l) {
            e.push(path, ValidationErrorKind::KeyframesNotSorted);
            return;
        }
        if t < clip.in_ms || t > clip.out_ms {
            e.push(
                format!("{path}[{j}]"),
                ValidationErrorKind::KeyframeOutsideClip { at_ms: t },
            );
        }
        last = Some(t);
    }
}

impl std::fmt::Display for MediaSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.describe())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn subtitles_burn_in_per_preset() {
        let mut s = Subtitles {
            burn_in: true,
            ..Default::default()
        };
        assert!(!s.burn_in_for("tiktok"), "nothing to burn without cues");
        s.cues.push(Cue {
            start_ms: 0,
            end_ms: 500,
            text: "Hallo".into(),
            words: vec![],
        });
        assert!(s.burn_in_for("tiktok"));
        assert!(
            !s.burn_in_for("youtube"),
            "long-form gets a caption track by default"
        );
        s.burn_in_presets.insert("youtube".into(), true);
        s.burn_in_presets.insert("tiktok".into(), false);
        assert!(s.burn_in_for("youtube"));
        assert!(!s.burn_in_for("tiktok"));
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["burn_in_presets"]["tiktok"], false);
        let style: SubtitleStyle = serde_json::from_value(
            serde_json::json!({ "karaoke_mode": "word_pop", "background_box": true }),
        )
        .unwrap();
        assert_eq!(style.karaoke_mode, Some(KaraokeMode::WordPop));
        assert_eq!(style.max_lines, 2);
    }

    use super::*;

    pub(crate) fn clip(path: &str, in_ms: u64, out_ms: u64) -> Clip {
        Clip {
            id: String::new(),
            source: MediaSource::path(path),
            in_ms,
            out_ms,
            speed: 1.0,
            crop: vec![],
            zoom: vec![],
            volume: 1.0,
            transition_in: None,
        }
    }

    fn codes(p: &Project) -> Vec<(String, String)> {
        match p.validate() {
            Ok(()) => vec![],
            Err(errs) => errs
                .into_iter()
                .map(|e| {
                    let v = serde_json::to_value(&e).unwrap();
                    (e.path, v["code"].as_str().unwrap().to_string())
                })
                .collect(),
        }
    }

    #[test]
    fn minimal_json_uses_defaults() {
        let json = r#"{"version":1,"canvas":{"width":1080,"height":1920,"fps":30},
          "video":[{"source":{"kind":"path","path":"a.mp4"},"in_ms":0,"out_ms":4000}]}"#;
        let mut p = Project::from_json(json).unwrap();
        assert_eq!(p.video[0].speed, 1.0);
        assert_eq!(p.video[0].volume, 1.0);
        assert_eq!(p.audio_fx.loudness_lufs, Some(-14.0));
        assert!(p.validate().is_ok());
        p.derive();
        assert_eq!(p.duration_ms, 4000);
        let back = Project::from_json(&p.to_json()).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn json_is_snake_case() {
        let mut p = Project::new(1920, 1080, 30.0);
        let mut c = clip("a.mp4", 0, 1000);
        c.transition_in = Some(Transition {
            kind: TransitionKind::Crossfade,
            duration_ms: 200,
        });
        p.video.push(c);
        p.markers.push(Marker {
            at_ms: 5,
            kind: MarkerKind::CutSuggestion,
            duration_ms: None,
            label: None,
            score: None,
            status: MarkerStatus::Pending,
            origin: None,
            id: String::new(),
        });
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["video"][0]["transition_in"]["kind"], "crossfade");
        assert_eq!(v["video"][0]["source"]["kind"], "path");
        assert_eq!(v["markers"][0]["kind"], "cut_suggestion");
        assert!(v["audio_fx"]["loudness_lufs"].is_number());
        let off: Project = serde_json::from_str(
            r#"{"version":1,"canvas":{"width":64,"height":64,"fps":25},"audio_fx":{"loudness_lufs":null}}"#,
        )
        .unwrap();
        assert_eq!(off.audio_fx.loudness_lufs, None);
    }

    #[test]
    fn duration_with_speed_and_crossfade() {
        let mut p = Project::new(1920, 1080, 30.0);
        p.video.push(clip("a", 0, 4000));
        let mut b = clip("b", 1000, 5000);
        b.speed = 2.0; // 2000 ms on the timeline
        b.transition_in = Some(Transition {
            kind: TransitionKind::Crossfade,
            duration_ms: 500,
        });
        p.video.push(b);
        p.intro = Some(ClipRef {
            source: MediaSource::path("intro.mp4"),
            in_ms: 0,
            out_ms: Some(1500),
        });
        p.derive();
        assert_eq!(p.timeline_ms(), 5500);
        assert_eq!(p.duration_ms, 7000);
        assert!(p.validate().is_ok());
    }

    #[test]
    fn reports_problems_with_paths() {
        let mut p = Project::new(1921, 1080, 0.0);
        p.version = 2;
        let mut c = clip("", 500, 100);
        c.speed = 10.0;
        c.crop = vec![
            CropKeyframe {
                at_ms: 50,
                x: 0.0,
                y: 0.0,
                w: 0.5,
                h: 1.0,
            },
            CropKeyframe {
                at_ms: 40,
                x: 0.6,
                y: 0.0,
                w: 0.6,
                h: 1.0,
            },
        ];
        p.video.push(c);
        let mut second = clip("b", 0, 1000);
        second.transition_in = Some(Transition {
            kind: TransitionKind::Crossfade,
            duration_ms: 900,
        });
        second.zoom.push(ZoomKeyframe {
            at_ms: 10,
            scale: 0.5,
            center_x: 0.5,
            center_y: 0.5,
            easing: Easing::Smooth,
        });
        p.video.push(second);
        p.overlays.push(Overlay {
            id: String::new(),
            kind: OverlayKind::Text,
            source: None,
            start_ms: 0,
            end_ms: 100,
            in_ms: 0,
            rect: Rect::FULL,
            opacity: 2.0,
            text: None,
            fade_ms: 0,
            ken_burns: false,
        });
        p.audio_fx.loudness_lufs = Some(3.0);
        let got = codes(&p);
        let want = [
            ("version", "unsupported_version"),
            ("canvas", "invalid_canvas"),
            ("canvas.fps", "invalid_fps"),
            ("video[0].source", "missing_source"),
            ("video[0]", "invalid_range"),
            ("video[0].speed", "invalid_speed"),
            ("video[0].crop", "keyframes_not_sorted"),
            ("video[0].crop[1]", "invalid_crop"),
            ("video[0].crop", "crop_size_changes"),
            ("video[1].zoom[0]", "invalid_zoom"),
            ("video[1].transition_in", "transition_too_long"),
            ("overlays[0].opacity", "invalid_opacity"),
            ("overlays[0].text", "missing_text"),
            ("audio_fx.loudness_lufs", "invalid_loudness"),
        ];
        for (path, code) in want {
            assert!(
                got.iter().any(|(p, c)| p == path && c == code),
                "missing {path} {code} in {got:?}"
            );
        }
    }

    #[test]
    fn empty_timeline_and_overlay_checks() {
        let mut p = Project::new(1080, 1920, 30.0);
        p.overlays.push(Overlay {
            id: "o".into(),
            kind: OverlayKind::Image,
            source: None,
            start_ms: 10,
            end_ms: 5,
            in_ms: 0,
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 1.0,
            },
            opacity: 1.0,
            text: None,
            fade_ms: 0,
            ken_burns: false,
        });
        p.audio.push(AudioTrack {
            id: String::new(),
            source: MediaSource::Asset { id: "x".into() },
            role: AudioRole::Music,
            start_ms: 0,
            in_ms: 0,
            out_ms: 1000,
            gain_db: 0.0,
            duck: true,
            fade_in_ms: 800,
            fade_out_ms: 800,
        });
        let got = codes(&p);
        for (path, code) in [
            ("video", "empty_timeline"),
            ("overlays[0]", "invalid_range"),
            ("overlays[0].rect", "invalid_rect"),
            ("overlays[0].source", "missing_source"),
            ("audio[0]", "fades_too_long"),
        ] {
            assert!(
                got.iter().any(|(p, c)| p == path && c == code),
                "{path} {code}: {got:?}"
            );
        }
    }

    fn track(path: &str, fade_in_ms: u64, fade_out_ms: u64) -> AudioTrack {
        AudioTrack {
            id: String::new(),
            source: MediaSource::path(path),
            role: AudioRole::Music,
            start_ms: 0,
            in_ms: 0,
            out_ms: 1000,
            gain_db: 0.0,
            duck: false,
            fade_in_ms,
            fade_out_ms,
        }
    }

    fn overlay(
        kind: OverlayKind,
        source: Option<&str>,
        text: Option<TextStyle>,
        fade_ms: u64,
    ) -> Overlay {
        Overlay {
            id: String::new(),
            kind,
            source: source.map(MediaSource::path),
            start_ms: 0,
            end_ms: 500,
            in_ms: 0,
            rect: Rect::FULL,
            opacity: 1.0,
            text,
            fade_ms,
            ken_burns: false,
        }
    }

    fn text(font_file: Option<&str>) -> TextStyle {
        TextStyle {
            text: "x".into(),
            font_size: 10,
            color: "#FFFFFF".into(),
            font_file: font_file.map(String::from),
            box_color: None,
            align: TextAlign::Center,
        }
    }

    #[test]
    fn rejects_unsafe_paths_everywhere() {
        let mut p = Project::new(1080, 1920, 30.0);
        p.video.push(clip("concat:a.mp4|b.mp4", 0, 1000));
        p.video.push(clip("-f", 0, 1000));
        p.intro = Some(ClipRef {
            source: MediaSource::path("http://evil.example/x.mp4"),
            in_ms: 0,
            out_ms: None,
        });
        p.audio
            .push(track("subfile,,start,0,end,9,,:/etc/passwd", 0, 0));
        p.watermark = Some(Watermark {
            source: MediaSource::path("pipe:0"),
            position: Corner::TopLeft,
            opacity: 1.0,
            size: 0.1,
            margin: 0.0,
        });
        p.overlays.push(overlay(
            OverlayKind::Text,
            None,
            Some(text(Some("file:/etc/passwd"))),
            0,
        ));
        p.overlays
            .push(overlay(OverlayKind::Video, Some("a\nb.mp4"), None, 0));
        let got = codes(&p);
        for path in [
            "video[0].source",
            "video[1].source",
            "intro.source",
            "audio[0].source",
            "watermark.source",
            "overlays[0].text.font_file",
            "overlays[1].source",
        ] {
            assert!(
                got.iter().any(|(p, c)| p == path && c == "unsafe_path"),
                "{path}: {got:?}"
            );
        }
    }

    #[test]
    fn huge_values_do_not_overflow() {
        let mut p = Project::new(1080, 1920, 30.0);
        p.video.push(clip("a.mp4", 0, 1000));
        p.overlays
            .push(overlay(OverlayKind::Text, None, Some(text(None)), u64::MAX));
        p.audio.push(track("m.mp3", u64::MAX, u64::MAX));
        p.intro = Some(ClipRef {
            source: MediaSource::path("i.mp4"),
            in_ms: u64::MAX,
            out_ms: Some(u64::MAX),
        });
        let got = codes(&p);
        assert!(
            got.iter()
                .any(|(p, c)| p == "overlays[0].fade_ms" && c == "fades_too_long"),
            "{got:?}"
        );
        assert!(
            got.iter()
                .any(|(p, c)| p == "audio[0]" && c == "fades_too_long"),
            "{got:?}"
        );
        assert!(
            got.iter()
                .any(|(p, c)| p == "intro" && c == "invalid_range"),
            "{got:?}"
        );
        p.derive();
    }

    #[test]
    fn policy_covers_every_path() {
        use crate::paths::SourcePolicy;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("media");
        std::fs::create_dir_all(&root).unwrap();
        let inside = root.join("a.mp4");
        std::fs::write(&inside, b"x").unwrap();
        let outside = dir.path().join("secret.mp4");
        std::fs::write(&outside, b"x").unwrap();
        let (inside, outside) = (
            inside.to_string_lossy().into_owned(),
            outside.to_string_lossy().into_owned(),
        );

        let mut p = Project::new(1080, 1920, 30.0);
        p.video.push(clip(&inside, 0, 1000));
        p.video.push(Clip {
            source: MediaSource::Media { id: "m1".into() },
            ..clip("x", 0, 1000)
        });
        p.intro = Some(ClipRef {
            source: MediaSource::path(&outside),
            in_ms: 0,
            out_ms: None,
        });
        p.audio.push(track(&outside, 0, 0));
        p.overlays.push(overlay(
            OverlayKind::Text,
            None,
            Some(text(Some(&outside))),
            0,
        ));
        p.overlays
            .push(overlay(OverlayKind::Broll, Some(&inside), None, 0));
        p.watermark = Some(Watermark {
            source: MediaSource::path(r"\\attacker\share\logo.png"),
            position: Corner::TopLeft,
            opacity: 1.0,
            size: 0.1,
            margin: 0.0,
        });
        let listed: Vec<String> = p.local_paths().into_iter().map(|(at, _)| at).collect();
        assert_eq!(
            listed,
            [
                "video[0].source",
                "intro.source",
                "overlays[1].source",
                "audio[0].source",
                "watermark.source",
                "overlays[0].text.font_file",
            ]
        );

        assert!(p.check_policy(&SourcePolicy::trusted()).is_err()); // UNC watermark
        p.watermark = None;
        assert!(p.check_policy(&SourcePolicy::trusted()).is_ok());
        let errs = p
            .check_policy(&SourcePolicy::restricted([root.clone()]))
            .unwrap_err();
        let at: Vec<&str> = errs.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(
            at,
            [
                "intro.source",
                "audio[0].source",
                "overlays[0].text.font_file"
            ]
        );
        assert!(errs.iter().all(|e| e.kind
            == ValidationErrorKind::UnsafePath {
                reason: "outside_allowed_roots".into()
            }));
    }

    #[test]
    fn colors() {
        assert_eq!(parse_color("#FF0080"), Some((255, 0, 128, 255)));
        assert_eq!(parse_color("#00000080"), Some((0, 0, 0, 128)));
        assert_eq!(parse_color("red"), None);
        assert_eq!(parse_color("#12345"), None);
    }

    #[test]
    fn resolves_sources() {
        let mut p = Project::new(64, 64, 25.0);
        p.video.push(Clip {
            source: MediaSource::Media { id: "m1".into() },
            ..clip("x", 0, 10)
        });
        p.video.push(clip("x", 0, 10));
        assert_eq!(p.sources().len(), 2);
        p.resolve_sources(|s| match s {
            MediaSource::Media { id } => Ok::<_, ()>(MediaSource::path(format!("/cache/{id}.mp4"))),
            other => Ok(other.clone()),
        })
        .unwrap();
        assert_eq!(p.video[0].source.local_path(), Some("/cache/m1.mp4"));
    }
}
