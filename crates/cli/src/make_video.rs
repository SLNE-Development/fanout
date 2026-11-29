//! "Mach mir ein Video" without the Studio: clips → beat-synced project with generated music, optionally
//! rendered. Mirrors `apps/studio/src/screens/makeVideo/pipeline.ts` (steps in docs/roadmap/make-video.md):
//!
//! 1. **analyse** – `fanout_media::analysis::analyze` per clip (a clip that fails still gives its middle part)
//! 2. **select** – sharpness at the top moments, best non-overlapping segments until 115 % of the target
//! 3. **music** – synth preset fitted to the length, rendered offline (beat grid from the render)
//! 4. **cut** – every cut on the music grid (bars; every 2 beats in drops/choruses), energy-matched order,
//!    the last clip ends with the music
//! 5. **reframe** – no face tracking here (that runs in the Studio's WebView): clips keep the renderer's
//!    centre crop
//! 6. **subtitles** – optional, when someone speaks and the whisper model is present: words mapped onto the
//!    timeline, cues in the shipped short-form look, burned in for vertical formats
//! 7. **sound** – optional whoosh stem at the cuts (`fanout_synth::render_sfx`)
//! 8. **project / render** – project JSON in the cache (or `output`), optional render with the direction's preset
//!
//! Everything runs on this computer; nothing is uploaded.

use std::collections::BTreeMap;
use std::path::PathBuf;

use fanout_media::analysis::{self, Analysis, AnalyzeOptions};
use fanout_media::project::{
    AudioRole, AudioTrack, Clip, Cue, KaraokeMode, Marker, MarkerKind, MarkerStatus, MediaSource,
    SubtitlePosition, SubtitleStyle, Subtitles, Word,
};
use fanout_media::{Preset, Project};
use fanout_synth::{BeatGrid, SfxKind, SfxMarker};
use serde::Serialize;
use serde_json::{Value, json};

use crate::config;
use crate::error::{Error, Result};
use crate::local::{self, Ctx, TranscribeArgs};

// ---------------------------------------------------------------------------------------------
// Inputs
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Tiktok,
    Reels,
    Shorts,
    Youtube,
}

impl Direction {
    pub fn parse(s: &str) -> Result<Direction> {
        Ok(match s.to_ascii_lowercase().as_str() {
            "tiktok" => Direction::Tiktok,
            "reels" | "instagram" => Direction::Reels,
            "shorts" => Direction::Shorts,
            "youtube" => Direction::Youtube,
            _ => {
                return Err(Error::invalid(format!(
                    "Unbekannte Richtung „{s}“ – tiktok, reels, shorts oder youtube."
                )));
            }
        })
    }

    pub fn size(self) -> (u32, u32) {
        match self {
            Direction::Youtube => (1920, 1080),
            _ => (1080, 1920),
        }
    }

    pub fn preset(self) -> Preset {
        match self {
            Direction::Tiktok => Preset::Tiktok,
            Direction::Reels => Preset::Reels,
            Direction::Shorts => Preset::Shorts,
            Direction::Youtube => Preset::Youtube,
        }
    }

    pub fn default_seconds(self) -> f64 {
        if self == Direction::Youtube {
            60.0
        } else {
            30.0
        }
    }

    fn vertical(self) -> bool {
        self != Direction::Youtube
    }
}

#[derive(Debug, Clone)]
pub struct MakeVideoArgs {
    /// Local clip paths, any order.
    pub clips: Vec<String>,
    /// Synth preset id or `auto` (from the prompt, fallback by platform).
    pub style: String,
    pub seconds: Option<f64>,
    pub direction: Direction,
    pub prompt: String,
    pub sound_design: bool,
    pub subtitles: bool,
    /// Whisper model / language / download for the subtitles.
    pub model: Option<String>,
    pub language: Option<String>,
    pub download_model: bool,
    pub render: bool,
    /// Project JSON target (allowed folder); the render lands next to it, else in the cache.
    pub output: Option<String>,
}

/// What happened in one step (shown to the user / Claude).
#[derive(Debug, Clone, Serialize)]
pub struct StepReport {
    pub step: &'static str,
    /// `done` | `skipped`
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Pure helpers (same rules as editor/music/beatSync.ts)
// ---------------------------------------------------------------------------------------------

/// Preset from the description when the style is `auto`.
pub fn style_from_prompt(prompt: &str, direction: Direction) -> &'static str {
    let p = prompt.to_lowercase();
    let rules: [(&[&str], &str); 8] = [
        (
            &[
                "ruhig", "entspann", "chill", "tutorial", "erklär", "kochen", "rezept", "lern",
            ],
            "lofi_chill",
        ),
        (
            &[
                "sport", "action", "fitness", "workout", "lauf", "training", "auto", "rennen",
            ],
            "techno_driving",
        ),
        (
            &[
                "natur",
                "landschaft",
                "reise",
                "urlaub",
                "berg",
                "meer",
                "film",
                "drohne",
            ],
            "ambient_cinematic",
        ),
        (
            &["party", "club", "tanz", "event", "feier", "festival"],
            "house",
        ),
        (&["retro", "gaming", "spiel", "80er", "neon"], "synthwave"),
        (
            &[
                "produkt",
                "firma",
                "unternehmen",
                "team",
                "launch",
                "angebot",
            ],
            "pop_corporate",
        ),
        (&["dunkel", "nacht", "spannung", "horror"], "techno_dark"),
        (
            &["hip hop", "hiphop", "hip-hop", "rap", "street", "reaktion"],
            "trap",
        ),
    ];
    for (words, id) in rules {
        if words.iter().any(|w| p.contains(w)) {
            return id;
        }
    }
    if direction == Direction::Youtube {
        "pop_corporate"
    } else {
        "house"
    }
}

/// A segment counts as speech from this voice-activity ratio (see `fanout_media::analysis::speech`).
pub const SPEECH_RATIO: f64 = 0.2;

/// Whether the cut material has speech (music ducks, subtitles are made): at least 20 % of its length
/// lies in segments whose voice-activity ratio reaches [`SPEECH_RATIO`].
pub fn speech_in_material(segments: &[(u64, f64)]) -> bool {
    let total: u64 = segments.iter().map(|s| s.0).sum();
    let speaking: u64 = segments
        .iter()
        .filter(|s| s.1 >= SPEECH_RATIO)
        .map(|s| s.0)
        .sum();
    total > 0 && speaking as f64 >= 0.2 * total as f64
}

/// 0.3 (blurry) … 1 (crisp) from the variance of the Laplacian; unknown = 0.8.
pub fn sharpness_factor(v: Option<f64>) -> f64 {
    match v {
        Some(v) if v.is_finite() => {
            if v < 50.0 {
                0.3
            } else {
                (0.55 + 0.45 * (v - 50.0) / 250.0).min(1.0)
            }
        }
        _ => 0.8,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MomentRef {
    pub start_ms: u64,
    pub end_ms: u64,
    pub score: f64,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub clip: usize,
    pub duration_ms: u64,
    pub moments: Vec<MomentRef>,
    /// Sharpness per moment (same order); `None` = unknown.
    pub sharpness: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Segment {
    pub clip: usize,
    pub in_ms: u64,
    pub out_ms: u64,
    pub score: f64,
}

/// Best segments to fill `target_ms`: one per clip first, then further rounds; no two segments of one clip
/// overlap or come closer than 500 ms; clips without moments give their middle. Result in clip order.
pub fn pick_segments(
    cands: &[Candidate],
    target_ms: f64,
    min_ms: f64,
    max_ms: f64,
) -> Vec<Segment> {
    let max_ms = max_ms.max(min_ms);
    let mut pool: Vec<Segment> = Vec::new();
    for c in cands {
        let dur = c.duration_ms as f64;
        if dur < min_ms.min(500.0) {
            continue;
        }
        let fallback = [MomentRef {
            start_ms: (dur / 2.0 - max_ms / 2.0).max(0.0) as u64,
            end_ms: (dur / 2.0 + max_ms / 2.0).min(dur) as u64,
            score: 0.3,
        }];
        let moments: &[MomentRef] = if c.moments.is_empty() {
            &fallback
        } else {
            &c.moments
        };
        for (mi, m) in moments.iter().enumerate() {
            let len = ((m.end_ms as f64 - m.start_ms as f64).max(min_ms))
                .min(max_ms)
                .min(dur);
            let mid = (m.start_ms + m.end_ms) as f64 / 2.0;
            let start = (mid - len / 2.0).max(0.0).min(dur - len).round();
            let sharp = sharpness_factor(c.sharpness.get(mi).copied().flatten());
            pool.push(Segment {
                clip: c.clip,
                in_ms: start as u64,
                out_ms: (start + len).round() as u64,
                score: m.score * sharp,
            });
        }
    }
    pool.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut chosen: Vec<Segment> = Vec::new();
    let mut per_clip: BTreeMap<usize, usize> = BTreeMap::new();
    let mut total = 0.0;
    let mut round = 0;
    while total < target_ms && round < 50 {
        let mut added = false;
        for s in &pool {
            if total >= target_ms {
                break;
            }
            if per_clip.get(&s.clip).copied().unwrap_or(0) != round {
                continue;
            }
            let near = chosen
                .iter()
                .any(|c| c.clip == s.clip && c.in_ms < s.out_ms + 500 && s.in_ms < c.out_ms + 500);
            if near {
                continue;
            }
            chosen.push(*s);
            per_clip.insert(s.clip, round + 1);
            total += (s.out_ms - s.in_ms) as f64;
            added = true;
        }
        if !added {
            break;
        }
        round += 1;
    }
    chosen.sort_by(|a, b| a.clip.cmp(&b.clip).then(a.in_ms.cmp(&b.in_ms)));
    chosen
}

/// The music grid in timeline ms (the music starts at 0).
#[derive(Debug, Clone, Default)]
pub struct TimelineGrid {
    pub beats: Vec<u64>,
    pub bars: Vec<u64>,
    /// (kind, start, end)
    pub sections: Vec<(String, u64, u64)>,
}

impl TimelineGrid {
    pub fn from_grid(g: &BeatGrid, length_ms: f64) -> TimelineGrid {
        let keep = |v: &f64| *v >= -1.0 && *v <= length_ms + 1.0;
        TimelineGrid {
            beats: g
                .beats_ms
                .iter()
                .filter(|v| keep(v))
                .map(|v| v.round() as u64)
                .collect(),
            bars: g
                .bars_ms
                .iter()
                .filter(|v| keep(v))
                .map(|v| v.round() as u64)
                .collect(),
            sections: g
                .sections
                .iter()
                .map(|s| {
                    (
                        s.kind.as_str().to_owned(),
                        s.start_ms.max(0.0).round() as u64,
                        s.end_ms.min(length_ms).round() as u64,
                    )
                })
                .filter(|(_, a, b)| b > a)
                .collect(),
        }
    }

    fn section_at(&self, t: u64) -> Option<&str> {
        self.sections
            .iter()
            .find(|(_, a, b)| t >= *a && t < *b)
            .map(|(k, _, _)| k.as_str())
    }
}

/// Energy weight of a section kind: drops/choruses 1, main parts 0.6, intro/outro/break 0.25.
pub fn section_energy(kind: Option<&str>) -> f64 {
    match kind {
        None => 0.5,
        Some("drop" | "chorus") => 1.0,
        Some("build" | "main" | "verse" | "bridge") => 0.6,
        Some(_) => 0.25,
    }
}

/// Cut points for "energy": every bar, plus every second beat inside drops/choruses.
pub fn energy_cut_points(grid: &TimelineGrid) -> Vec<u64> {
    let bars: Vec<u64> = if grid.bars.is_empty() {
        grid.beats.iter().step_by(4).copied().collect()
    } else {
        grid.bars.clone()
    };
    let phase = bars
        .first()
        .and_then(|first| grid.beats.iter().position(|b| b.abs_diff(*first) < 2))
        .unwrap_or(0);
    let mut points = bars;
    if !grid.sections.is_empty() {
        points.extend(
            grid.beats
                .iter()
                .enumerate()
                .filter(|(i, _)| (*i as i64 - phase as i64).rem_euclid(2) == 0)
                .map(|(_, b)| *b)
                .filter(|b| section_energy(grid.section_at(*b)) >= 1.0),
        );
    }
    points.sort_unstable();
    points.dedup();
    points
}

fn nearest_in(points: &[u64], t: u64, lo: u64, hi: u64) -> Option<u64> {
    points
        .iter()
        .copied()
        .filter(|p| *p >= lo && *p <= hi)
        .min_by_key(|p| p.abs_diff(t))
}

/// What the cut knows about each segment.
#[derive(Debug, Clone, Copy)]
pub struct Facts {
    pub source_duration: u64,
    /// Mean energy 0..1.
    pub energy: f64,
}

/// Segment order so the most energetic segments land in the strongest parts of the music.
pub fn energy_order(segments: &[Segment], facts: &[Facts], grid: &TimelineGrid) -> Vec<usize> {
    let mut t = 0u64;
    let slots: Vec<f64> = segments
        .iter()
        .map(|s| {
            let len = s.out_ms - s.in_ms;
            let mid = t + len / 2;
            t += len;
            section_energy(grid.section_at(mid)) + mid as f64 * 1e-9
        })
        .collect();
    let mut slot_rank: Vec<usize> = (0..segments.len()).collect();
    slot_rank.sort_by(|a, b| slots[*b].total_cmp(&slots[*a]));
    let mut clip_rank: Vec<usize> = (0..segments.len()).collect();
    clip_rank.sort_by(|a, b| facts[*b].energy.total_cmp(&facts[*a].energy).then(a.cmp(b)));
    let mut out = vec![0; segments.len()];
    for (rank, slot) in slot_rank.iter().enumerate() {
        out[*slot] = clip_rank[rank];
    }
    out
}

/// Segments of one clip keep their original order (the slots they got stay, only who fills them is sorted): someone
/// speaking must not answer before the question, and the subtitles stay chronological. `segments` lists each clip's
/// segments in source order (as `pick_segments` returns them). Same rule as the Studio's `keepSourceOrder`.
pub fn keep_source_order(order: Vec<usize>, segments: &[Segment]) -> Vec<usize> {
    let mut result = order.clone();
    let mut clips: Vec<usize> = order.iter().map(|i| segments[*i].clip).collect();
    clips.sort_unstable();
    clips.dedup();
    for clip in clips {
        let slots: Vec<usize> = (0..order.len()).filter(|s| segments[order[*s]].clip == clip).collect();
        let mut members: Vec<usize> = slots.iter().map(|s| order[*s]).collect();
        members.sort_unstable();
        for (slot, member) in slots.into_iter().zip(members) {
            result[slot] = member;
        }
    }
    result
}

/// Cuts the segments onto the grid. Returns `(segments in timeline order, cut times)`; the last segment ends
/// exactly at `end_ms` (later ones are dropped).
pub fn beat_cut(
    segments: &[Segment],
    facts: &[Facts],
    grid: &TimelineGrid,
    end_ms: u64,
) -> (Vec<Segment>, Vec<u64>) {
    const MIN_CLIP: u64 = 400;
    let points = energy_cut_points(grid);
    let order = if segments.len() > 1 {
        keep_source_order(energy_order(segments, facts, grid), segments)
    } else {
        (0..segments.len()).collect()
    };
    let mut out = Vec::new();
    let mut cuts = Vec::new();
    let mut cursor = 0u64;
    for (k, &i) in order.iter().enumerate() {
        if cursor + MIN_CLIP / 2 >= end_ms {
            break;
        }
        let s = segments[i];
        let want = s.out_ms - s.in_ms;
        let max_len = want.max(facts[i].source_duration.saturating_sub(s.in_ms));
        let last = k == order.len() - 1 || cursor + want >= end_ms;
        let end = if last {
            Some(cursor + max_len.min(end_ms - cursor))
        } else {
            // No bar/2-beat point within reach (short source, slow tempo): fall back to any beat rather
            // than cutting off the grid (lo-fi at 77 BPM had 3 of 9 cuts between beats).
            nearest_in(&points, cursor + want, cursor + MIN_CLIP, cursor + max_len).or_else(|| {
                nearest_in(
                    &grid.beats,
                    cursor + want,
                    cursor + MIN_CLIP,
                    cursor + max_len,
                )
            })
        };
        let len = end
            .unwrap_or(cursor + want)
            .saturating_sub(cursor)
            .max(MIN_CLIP);
        out.push(Segment {
            out_ms: s.in_ms + len,
            ..s
        });
        cursor += len;
        if !last {
            cuts.push(cursor);
        } else {
            break;
        }
    }
    (out, cuts)
}

/// Beat markers (downbeats score 1 with a bar number, other beats 0.4).
pub fn beat_markers(grid: &TimelineGrid, total_ms: u64) -> Vec<Marker> {
    let mut bar = 0;
    grid.beats
        .iter()
        .filter(|t| **t <= total_ms)
        .enumerate()
        .map(|(i, &t)| {
            let down = grid.bars.contains(&t);
            if down {
                bar += 1;
            }
            Marker {
                id: format!("marker_beat_{i}"),
                at_ms: t,
                kind: MarkerKind::Beat,
                duration_ms: None,
                label: Some(if down {
                    format!("Takt {bar}")
                } else {
                    "Beat".into()
                }),
                score: Some(if down { 1.0 } else { 0.4 }),
                status: MarkerStatus::Accepted,
                origin: Some("music".into()),
            }
        })
        .collect()
}

/// Whoosh at every cut (closer than 250 ms to the previous one: skipped), at -13 dB.
pub fn sound_design_markers(cuts: &[u64], total_ms: u64) -> Vec<SfxMarker> {
    let mut out: Vec<SfxMarker> = Vec::new();
    for &c in cuts {
        if c > total_ms
            || out
                .last()
                .is_some_and(|m| (c as f64 - m.at_ms).abs() < 250.0)
        {
            continue;
        }
        out.push(SfxMarker {
            at_ms: c as f64,
            kind: SfxKind::Whoosh,
            length_ms: None,
            gain_db: -13.0,
        });
    }
    out
}

/// Audio track for the music (or the SFX stem), as in the Studio.
pub fn music_track(
    id: &str,
    path: &str,
    total_ms: u64,
    duration_ms: u64,
    duck: bool,
    role: AudioRole,
) -> AudioTrack {
    let len = total_ms.min(duration_ms).max(500);
    let sfx = role == AudioRole::Sfx;
    AudioTrack {
        id: id.into(),
        source: MediaSource::path(path),
        role,
        start_ms: 0,
        in_ms: 0,
        out_ms: len,
        gain_db: if sfx {
            -4.0
        } else if duck {
            -10.0
        } else {
            -6.0
        },
        duck: !sfx && duck,
        fade_in_ms: if sfx { 0 } else { 500.min(len / 8) },
        fade_out_ms: if sfx { 0 } else { 2000.min(len / 6) },
    }
}

/// The shipped subtitle look ("Bold Gelb" for vertical videos, "Minimal unten" for landscape).
pub fn default_subtitle_style(width: u32, height: u32) -> SubtitleStyle {
    let k = width.min(height) as f64 / 1080.0;
    let scale = |v: f64| (v * k).round() as u32;
    if height > width {
        SubtitleStyle {
            font: "Arial Black".into(),
            font_size: scale(96.0),
            primary_color: "#FFFFFF".into(),
            highlight_color: "#FFD400".into(),
            outline_color: "#000000".into(),
            outline_width: (6.0 * k) as f32,
            bold: true,
            uppercase: true,
            karaoke: true,
            position: SubtitlePosition::Center,
            margin_v: 0.3,
            max_chars_per_line: 16,
            max_lines: 2,
            shadow: (3.0 * k) as f32,
            back_color: Some("#000000A0".into()),
            karaoke_mode: Some(KaraokeMode::WordHighlight),
            ..SubtitleStyle::default()
        }
    } else {
        SubtitleStyle {
            font: "Arial".into(),
            font_size: scale(56.0),
            outline_width: (2.0 * k) as f32,
            shadow: (2.0 * k) as f32,
            back_color: Some("#00000080".into()),
            position: SubtitlePosition::Bottom,
            margin_v: 0.08,
            max_chars_per_line: 54,
            max_lines: 2,
            karaoke_mode: Some(KaraokeMode::None),
            ..SubtitleStyle::default()
        }
    }
}

/// Words of a source transcript inside each clip, moved onto the timeline (one segment per clip).
pub fn timeline_transcript(
    clips: &[Clip],
    transcripts: &BTreeMap<String, fanout_transcribe::Transcript>,
) -> fanout_transcribe::Transcript {
    let mut segments = Vec::new();
    let mut language = "de".to_owned();
    let mut t0 = 0u64;
    for c in clips {
        let len = c.timeline_ms();
        if let Some(t) = c.source.local_path().and_then(|p| transcripts.get(p)) {
            language.clone_from(&t.language);
            let words: Vec<fanout_transcribe::Word> = t
                .words()
                .filter(|w| {
                    w.start_ms >= c.in_ms && w.end_ms <= c.out_ms && !w.text.trim().is_empty()
                })
                .map(|w| fanout_transcribe::Word {
                    start_ms: t0 + w.start_ms - c.in_ms,
                    end_ms: t0 + w.end_ms - c.in_ms,
                    text: w.text.trim().to_owned(),
                    prob: w.prob,
                })
                .collect();
            if let (Some(first), Some(last)) = (words.first(), words.last()) {
                segments.push(fanout_transcribe::Segment {
                    start_ms: first.start_ms,
                    end_ms: last.end_ms,
                    text: words
                        .iter()
                        .map(|w| w.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" "),
                    words,
                });
            }
        }
        t0 += len;
    }
    fanout_transcribe::Transcript { language, segments }
}

/// Project cues from the timeline transcript, grouped for the style's line limits.
pub fn cues_for(t: &fanout_transcribe::Transcript, style: &SubtitleStyle) -> Vec<Cue> {
    let opts = fanout_transcribe::CueOptions {
        max_chars_per_line: style.max_chars_per_line.max(1) as usize,
        max_lines: style.max_lines.max(1) as usize,
        ..Default::default()
    };
    fanout_transcribe::build_cues(t, &opts)
        .into_iter()
        .map(|c| {
            let words: Vec<Word> = c
                .lines
                .iter()
                .flatten()
                .map(|w| Word {
                    start_ms: w.start_ms,
                    end_ms: w.end_ms,
                    text: w.text.clone(),
                })
                .collect();
            Cue {
                start_ms: c.start_ms,
                end_ms: c.end_ms,
                text: words
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
                words,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Pipeline
// ---------------------------------------------------------------------------------------------

/// Runs the pipeline. `step` is called with progress notes (step id, German note).
pub async fn make_video(
    ctx: &Ctx,
    args: &MakeVideoArgs,
    mut step: impl FnMut(&str, &str),
) -> Result<Value> {
    if args.clips.is_empty() {
        return Err(Error::invalid("Mindestens einen Clip angeben."));
    }
    let mut steps: Vec<StepReport> = Vec::new();
    fn report(
        s: &mut Vec<StepReport>,
        step: &'static str,
        state: &'static str,
        note: Option<String>,
    ) {
        s.push(StepReport { step, state, note });
    }
    let target_s = args
        .seconds
        .unwrap_or(args.direction.default_seconds())
        .clamp(
            5.0,
            if args.direction.vertical() {
                90.0
            } else {
                300.0
            },
        );
    let target_ms = target_s * 1000.0;
    let ff = ctx.ffmpeg().await?;

    // 1. Analyse ---------------------------------------------------------------------------------
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut analyses: Vec<Option<Analysis>> = Vec::new();
    for (i, c) in args.clips.iter().enumerate() {
        let p = ctx.input(c)?;
        step(
            "analyse",
            &format!("Clip {} von {} ansehen", i + 1, args.clips.len()),
        );
        let a = match analysis::analyze(&ff, &p, AnalyzeOptions::default(), None, None).await {
            Ok(a) => Some(a),
            Err(_) => fanout_media::probe(&ff, &p, None)
                .await
                .ok()
                .map(|info| Analysis {
                    info,
                    silences: Vec::new(),
                    loudness: None,
                    energy: None,
                    beats: None,
                    scenes: Vec::new(),
                    moments: Vec::new(),
                }),
        };
        paths.push(p);
        analyses.push(a);
    }
    let usable: Vec<usize> = (0..analyses.len())
        .filter(|i| {
            analyses[*i]
                .as_ref()
                .is_some_and(|a| a.info.video.is_some() && !a.info.is_image)
        })
        .collect();
    if usable.is_empty() {
        return Err(Error::invalid("Keiner der Clips enthält ein Video."));
    }
    report(
        &mut steps,
        "analyse",
        "done",
        Some(format!(
            "{} von {} Clips nutzbar",
            usable.len(),
            args.clips.len()
        )),
    );

    // 2. Select ----------------------------------------------------------------------------------
    step("select", "Beste Stellen auswählen");
    let mut cands = Vec::new();
    for &i in &usable {
        let a = analyses[i].as_ref().expect("usable");
        let moments: Vec<MomentRef> = a
            .moments
            .iter()
            .take(8)
            .map(|m| MomentRef {
                start_ms: m.start_ms,
                end_ms: m.end_ms,
                score: m.score as f64,
            })
            .collect();
        let mut sharpness = Vec::new();
        for m in &moments {
            sharpness.push(
                analysis::sharpness_at(&ff, &paths[i], (m.start_ms + m.end_ms) / 2, None)
                    .await
                    .ok(),
            );
        }
        cands.push(Candidate {
            clip: i,
            duration_ms: a.info.duration_ms,
            moments,
            sharpness,
        });
    }
    let max_ms = if target_ms > 45_000.0 { 6000.0 } else { 4000.0 };
    let segments = pick_segments(&cands, target_ms * 1.15, 1200.0, max_ms);
    if segments.is_empty() {
        return Err(Error::invalid(
            "In den Clips wurde nichts Brauchbares gefunden – sind sie sehr kurz?",
        ));
    }
    let material_ms: u64 = segments.iter().map(|s| s.out_ms - s.in_ms).sum();
    report(
        &mut steps,
        "select",
        "done",
        Some(format!("{} Stellen", segments.len())),
    );

    // 3. Music -----------------------------------------------------------------------------------
    step("music", "Musik erzeugen");
    let style = if args.style.trim().is_empty() || args.style == "auto" {
        style_from_prompt(&args.prompt, args.direction).to_owned()
    } else {
        args.style.clone()
    };
    let seconds = target_s.min(material_ms as f64 / 1000.0).max(5.0);
    let params = fanout_synth::PresetParams {
        seconds: Some(seconds),
        intensity: Some(0.7),
        variation: Some(0),
        ..Default::default()
    };
    let song = local::synth_instantiate(&style, &params)?;
    let rendered =
        fanout_synth::render_with(&song, &fanout_synth::RenderOptions::default(), &mut |_| {
            true
        })?;
    let music_path = ctx.output(
        None,
        "music",
        &format!(
            "music-{style}-{}.wav",
            chrono::Utc::now().format("%Y%m%d-%H%M%S")
        ),
    )?;
    rendered
        .mix
        .write_wav(&music_path, fanout_synth::BitDepth::default())?;
    let music_ms = rendered.mix.duration_ms().round() as u64;
    report(
        &mut steps,
        "music",
        "done",
        Some(format!("{} ({} BPM)", song.title, song.bpm)),
    );

    // 4. Beat cut --------------------------------------------------------------------------------
    step("cut", "Im Takt schneiden");
    let grid = TimelineGrid::from_grid(&rendered.grid, music_ms as f64);
    let facts: Vec<Facts> = segments
        .iter()
        .map(|s| {
            let a = analyses[s.clip].as_ref().expect("usable");
            Facts {
                source_duration: a.info.duration_ms,
                energy: a
                    .energy
                    .as_ref()
                    .map(|e| e.mean(s.in_ms, s.out_ms) as f64)
                    .unwrap_or(s.score),
            }
        })
        .collect();
    let (cut, cuts) = beat_cut(&segments, &facts, &grid, music_ms);
    report(
        &mut steps,
        "cut",
        "done",
        Some(format!("{} Schnitte", cuts.len())),
    );

    // Project --------------------------------------------------------------------------------------
    let (w, h) = args.direction.size();
    let mut project = Project::new(w, h, 30.0);
    project.video = cut
        .iter()
        .enumerate()
        .map(|(n, s)| Clip {
            id: format!("clip_{n}"),
            source: MediaSource::path(project_path(&paths[s.clip])),
            in_ms: s.in_ms,
            out_ms: s.out_ms,
            speed: 1.0,
            crop: Vec::new(),
            zoom: Vec::new(),
            volume: 1.0,
            transition_in: None,
        })
        .collect();
    let total: u64 = project.video.iter().map(Clip::timeline_ms).sum();
    // Someone speaks: voice-activity estimate on every used segment (with 1 s of context). "Not silent"
    // was not enough – a tone, hum or noise bed made every clip "speech", so all of them were transcribed
    // (minutes of whisper) and the music ducked under a test tone.
    let mut voiced_segments: Vec<(u64, f64)> = Vec::new();
    let mut speaking: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for s in &cut {
        let has_audio = analyses[s.clip].as_ref().is_some_and(|a| a.info.has_audio);
        let len = s.out_ms - s.in_ms;
        let ratio = if has_audio {
            let range = (s.in_ms.saturating_sub(1000), s.out_ms + 1000);
            match analysis::decode_mono(&ff, &paths[s.clip], 16_000, Some(range), None).await {
                Ok(pcm) => analysis::estimate_speech(&pcm).ratio,
                Err(_) => 0.0,
            }
        } else {
            0.0
        };
        if ratio >= SPEECH_RATIO {
            speaking.insert(s.clip);
        }
        voiced_segments.push((len, ratio));
    }
    let speech = speech_in_material(&voiced_segments);
    project.audio = vec![music_track(
        "aud_music",
        &config::display(&music_path),
        total,
        music_ms,
        speech,
        AudioRole::Music,
    )];
    project.markers = beat_markers(&grid, total);

    // 5. Reframe: centre crop (face tracking runs in the Studio) ----------------------------------
    let off_aspect = cut.iter().filter(|s| {
        analyses[s.clip]
            .as_ref()
            .and_then(|a| a.info.video.as_ref())
            .is_some_and(|v| {
                let (vw, vh) = (
                    v.display_width.max(1) as f64,
                    v.display_height.max(1) as f64,
                );
                (vw / vh - w as f64 / h as f64).abs() > 0.01
            })
    });
    let n_off = off_aspect.count();
    report(
        &mut steps,
        "reframe",
        if n_off > 0 { "done" } else { "skipped" },
        Some(if n_off > 0 {
            format!(
                "{n_off} Clips mittig zugeschnitten – Gesichtsverfolgung gibt es im Studio unter „Effekte“"
            )
        } else {
            "Clips haben schon das Format".into()
        }),
    );

    // 6. Subtitles ---------------------------------------------------------------------------------
    if !args.subtitles {
        report(
            &mut steps,
            "subtitles",
            "skipped",
            Some("nicht gewählt".into()),
        );
    } else if !speech {
        report(
            &mut steps,
            "subtitles",
            "skipped",
            Some("niemand spricht".into()),
        );
    } else {
        step("subtitles", "Sprache erkennen");
        let targs = TranscribeArgs {
            model: args.model.clone(),
            language: args.language.clone(),
            download: args.download_model,
            initial_prompt: None,
        };
        let mut transcripts = BTreeMap::new();
        let mut failure: Option<Error> = None;
        for (c, s) in project.video.iter().zip(&cut) {
            let Some(p) = c.source.local_path() else {
                continue;
            };
            // Only clips where someone speaks are transcribed.
            if transcripts.contains_key(p) || !speaking.contains(&s.clip) {
                continue;
            }
            match local::transcribe(ctx, p, &targs, None).await {
                Ok((t, _)) => {
                    transcripts.insert(p.to_owned(), t);
                }
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
        }
        match failure {
            Some(e) => report(&mut steps, "subtitles", "skipped", Some(e.full())),
            None => {
                let t = timeline_transcript(&project.video, &transcripts);
                let style = default_subtitle_style(w, h);
                let cues = cues_for(&t, &style);
                let n = cues.len();
                if n > 0 {
                    project.subtitles = Some(Subtitles {
                        cues,
                        style,
                        burn_in: args.direction.vertical(),
                        burn_in_presets: BTreeMap::new(),
                        language: Some(t.language.clone()),
                        youtube_captions: Some(true),
                    });
                }
                report(
                    &mut steps,
                    "subtitles",
                    if n > 0 { "done" } else { "skipped" },
                    Some(if n > 0 {
                        format!("{n} Untertitel")
                    } else {
                        "keine Wörter erkannt".into()
                    }),
                );
            }
        }
    }

    // 7. Sound design ------------------------------------------------------------------------------
    let mut sfx_path: Option<PathBuf> = None;
    if args.sound_design {
        let markers = sound_design_markers(&cuts, total);
        if markers.is_empty() {
            report(
                &mut steps,
                "sound",
                "skipped",
                Some("keine Schnitte".into()),
            );
        } else {
            step("sound", "Soundeffekte");
            let pcm = fanout_synth::render_sfx(&markers, Some(total as f64), 7);
            let p = ctx.output(
                None,
                "music",
                &format!("sfx-{}.wav", chrono::Utc::now().format("%Y%m%d-%H%M%S")),
            )?;
            pcm.write_wav(&p, fanout_synth::BitDepth::Pcm24)?;
            project.audio.push(music_track(
                "sfx_cuts",
                &config::display(&p),
                total,
                total,
                false,
                AudioRole::Sfx,
            ));
            report(
                &mut steps,
                "sound",
                "done",
                Some(format!("{} Effekte", markers.len())),
            );
            sfx_path = Some(p);
        }
    } else {
        report(&mut steps, "sound", "skipped", Some("nicht gewählt".into()));
    }

    // 8. Project file + render ---------------------------------------------------------------------
    project.derive();
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let project_path = ctx.output(
        args.output.as_deref(),
        "projects",
        &format!("video-{stamp}.json"),
    )?;
    std::fs::write(&project_path, project.to_json())?;
    report(
        &mut steps,
        "project",
        "done",
        Some(format!("{} s", total / 1000)),
    );
    let mut render = Value::Null;
    if args.render {
        step("render", "Video erstellen");
        let out = project_path.with_extension("mp4");
        let out = if args.output.is_some() {
            Some(out.to_string_lossy().into_owned())
        } else {
            None
        };
        render =
            local::render_project(ctx, &project, args.direction.preset(), out.as_deref(), None)
                .await?;
        report(&mut steps, "render", "done", None);
    }
    Ok(json!({
        "project_path": config::display(&project_path),
        "duration_ms": total,
        "canvas": { "width": w, "height": h },
        "style": style,
        "music_path": config::display(&music_path),
        "sfx_path": sfx_path.as_ref().map(|p| config::display(p)),
        "clips": project.video.len(),
        "cuts_ms": cuts,
        "subtitles": project.subtitles.as_ref().map(|s| s.cues.len()).unwrap_or(0),
        "steps": steps,
        "render": render,
        "next": "Im Studio öffnen oder mit create_draft_from_file (gerendertes Video) als Entwurf anlegen; Musik mit upload_file (target asset) teilen.",
    }))
}

/// Clip path as stored in the project: absolute, so the project JSON renders from any working directory
/// (relative clip arguments were written as given, and `fanout media render <project>` from elsewhere
/// failed with "No such file or directory").
pub fn project_path(p: &std::path::Path) -> String {
    config::display(&std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_of_one_clip_stay_in_order() {
        let seg = |clip, in_ms| Segment { clip, in_ms, out_ms: in_ms + 1000, score: 0.5 };
        let segments = [seg(0, 0), seg(0, 5000), seg(1, 0)];
        assert_eq!(keep_source_order(vec![1, 2, 0], &segments), vec![0, 2, 1]);
        assert_eq!(keep_source_order(vec![2, 0, 1], &segments), vec![2, 0, 1]);
    }

    /// Regression: clips with a steady tone or noise bed counted as speech ("> 35 % not silent").
    #[test]
    fn speech_needs_voice_activity_not_just_sound() {
        // 9 loud but non-speech segments (ratio 0) → no speech.
        assert!(!speech_in_material(&[(2000, 0.0); 9]));
        // One speaking segment of six similar ones is enough to subtitle and duck.
        let mut v = vec![(2000u64, 0.0f64); 5];
        v.push((3000, 0.6));
        assert!(speech_in_material(&v));
        assert!(!speech_in_material(&[]));
    }

    #[test]
    fn project_paths_are_absolute() {
        let p = project_path(std::path::Path::new("clip.mp4"));
        assert!(std::path::Path::new(&p).is_absolute(), "{p}");
        assert!(p.ends_with("clip.mp4"));
    }

    fn cand(clip: usize, dur: u64, moments: &[(u64, u64, f64)]) -> Candidate {
        Candidate {
            clip,
            duration_ms: dur,
            moments: moments
                .iter()
                .map(|&(a, b, s)| MomentRef {
                    start_ms: a,
                    end_ms: b,
                    score: s,
                })
                .collect(),
            sharpness: Vec::new(),
        }
    }

    #[test]
    fn picks_one_segment_per_clip_first_without_overlap() {
        let c = [
            cand(
                0,
                20_000,
                &[(1000, 4000, 0.9), (1500, 4500, 0.85), (10_000, 13_000, 0.5)],
            ),
            cand(1, 8000, &[(2000, 5000, 0.4)]),
        ];
        let s = pick_segments(&c, 8000.0, 1200.0, 4000.0);
        assert!(
            s.iter().any(|x| x.clip == 1),
            "every clip contributes before seconds"
        );
        let zero: Vec<_> = s.iter().filter(|x| x.clip == 0).collect();
        for (i, a) in zero.iter().enumerate() {
            for b in &zero[i + 1..] {
                assert!(
                    a.out_ms + 500 <= b.in_ms || b.out_ms + 500 <= a.in_ms,
                    "no near-duplicates"
                );
            }
        }
        assert!(
            s.windows(2)
                .all(|w| (w[0].clip, w[0].in_ms) <= (w[1].clip, w[1].in_ms))
        );
        // A clip without moments gives its middle.
        let m = pick_segments(&[cand(0, 10_000, &[])], 2000.0, 1200.0, 4000.0);
        assert_eq!((m[0].in_ms, m[0].out_ms), (3000, 7000));
    }

    #[test]
    fn beat_cut_lands_on_bars_and_ends_with_the_music() {
        let grid = TimelineGrid {
            beats: (0..32).map(|i| i * 500).collect(),
            bars: (0..8).map(|i| i * 2000).collect(),
            sections: vec![("intro".into(), 0, 4000), ("drop".into(), 4000, 16_000)],
        };
        let segs: Vec<Segment> = (0..5)
            .map(|i| Segment {
                clip: i,
                in_ms: 0,
                out_ms: 3000,
                score: 0.5,
            })
            .collect();
        let facts = vec![
            Facts {
                source_duration: 10_000,
                energy: 0.5
            };
            5
        ];
        let (out, cuts) = beat_cut(&segs, &facts, &grid, 12_000);
        let points = energy_cut_points(&grid);
        assert!(cuts.iter().all(|c| points.contains(c)), "{cuts:?}");
        let total: u64 = out.iter().map(|s| s.out_ms - s.in_ms).sum();
        assert_eq!(total, 12_000);
        // Drops get every second beat as a cut point, intros only bars.
        assert!(points.contains(&5000) && !points.contains(&1000));
    }

    /// Regression: a 2 s source segment at 76.8 BPM (bar 3125 ms) could reach no bar, and the cut landed at
    /// 2000 ms – between beats. It now falls back to the nearest reachable beat.
    #[test]
    fn short_sources_fall_back_to_beats() {
        let beat = 781u64;
        let grid = TimelineGrid {
            beats: (0..40).map(|i| i * beat).collect(),
            bars: (0..10).map(|i| i * 4 * beat).collect(),
            sections: vec![("main".into(), 0, 40 * beat)],
        };
        let segs = [
            Segment {
                clip: 0,
                in_ms: 6000,
                out_ms: 8000,
                score: 0.9,
            },
            Segment {
                clip: 1,
                in_ms: 0,
                out_ms: 4000,
                score: 0.5,
            },
            Segment {
                clip: 2,
                in_ms: 0,
                out_ms: 4000,
                score: 0.5,
            },
        ];
        let facts = [
            Facts {
                source_duration: 8000,
                energy: 0.1, // least energetic: goes first, where only beats are reachable
            },
            Facts {
                source_duration: 10_000,
                energy: 0.5,
            },
            Facts {
                source_duration: 10_000,
                energy: 0.4,
            },
        ];
        let (_, cuts) = beat_cut(&segs, &facts, &grid, 8 * beat * 2);
        assert!(!cuts.is_empty());
        assert!(cuts.iter().all(|c| grid.beats.contains(c)), "{cuts:?}");
    }

    #[test]
    fn style_markers_and_subtitles() {
        assert_eq!(
            style_from_prompt("Ruhiges Kochvideo", Direction::Reels),
            "lofi_chill"
        );
        assert_eq!(style_from_prompt("", Direction::Youtube), "pop_corporate");
        let m = sound_design_markers(&[1000, 1100, 3000], 4000);
        assert_eq!(m.len(), 2);
        let clips = vec![
            Clip {
                id: "a".into(),
                source: MediaSource::path("x.mp4"),
                in_ms: 10_000,
                out_ms: 12_000,
                speed: 1.0,
                crop: vec![],
                zoom: vec![],
                volume: 1.0,
                transition_in: None,
            },
            Clip {
                id: "b".into(),
                source: MediaSource::path("x.mp4"),
                in_ms: 0,
                out_ms: 1000,
                speed: 1.0,
                crop: vec![],
                zoom: vec![],
                volume: 1.0,
                transition_in: None,
            },
        ];
        let w = |a, b, t: &str| fanout_transcribe::Word {
            start_ms: a,
            end_ms: b,
            text: t.into(),
            prob: 1.0,
        };
        let t = fanout_transcribe::Transcript {
            language: "de".into(),
            segments: vec![fanout_transcribe::Segment {
                start_ms: 0,
                end_ms: 12_000,
                text: String::new(),
                words: vec![
                    w(200, 500, "Hallo"),
                    w(5000, 5200, "weg"),
                    w(10_500, 11_000, "Welt"),
                ],
            }],
        };
        let mut map = BTreeMap::new();
        map.insert("x.mp4".to_owned(), t);
        let tl = timeline_transcript(&clips, &map);
        let words: Vec<_> = tl.words().map(|w| (w.start_ms, w.text.as_str())).collect();
        assert_eq!(words, vec![(500, "Welt"), (2200, "Hallo")]);
        let cues = cues_for(&tl, &default_subtitle_style(1080, 1920));
        assert!(!cues.is_empty());
    }
}
