//! Compiles a song into timed note events, automation curves and the beat grid.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::dsp::SR;
use crate::error::{Error, Result};
use crate::instrument::Instrument;
use crate::notation::{self, Node, PitchEnv, PitchSpec};
use crate::rng::{Rng, hash_str};
use crate::song::{
    Automation, Curve, LfoShape, Param, Pattern, SectionKind, SectionSlot, Song, Track, key_matches,
};
use crate::theory::{Scale, parse_pitch_class};

#[derive(Debug, Clone, Copy)]
pub struct PitchContext {
    pub root_pc: i32,
    pub scale: Scale,
}

impl PitchContext {
    pub fn new(song: &Song) -> Result<Self> {
        Ok(Self {
            root_pc: parse_pitch_class(&song.key)
                .ok_or_else(|| Error::Invalid(format!("invalid key `{}`", song.key)))?,
            scale: song.scale,
        })
    }
}

/// A pattern with library defaults merged and notation parsed.
#[derive(Debug, Clone)]
pub struct ResolvedPattern {
    pub nodes: Vec<Node>,
    pub grid: u32,
    pub gate: f32,
    pub vel: f32,
    pub prob: f32,
    pub humanize: f32,
    pub transpose: i32,
    pub env: PitchEnv,
    pub default_note: Vec<PitchSpec>,
}

impl ResolvedPattern {
    pub fn bars(&self) -> f64 {
        self.nodes.len() as f64 / self.grid as f64
    }
}

/// Merge a pattern over its library base (if any).
pub fn merge_lib(p: &Pattern) -> Result<Pattern> {
    let Some(lib) = &p.lib else {
        return Ok(p.clone());
    };
    let mut base =
        crate::presets::library::pattern(lib).ok_or_else(|| Error::UnknownPattern(lib.clone()))?;
    if p.steps.is_some() {
        base.steps = p.steps.clone();
        base.notes = None;
    }
    if p.notes.is_some() {
        base.notes = p.notes.clone();
        base.steps = None;
    }
    macro_rules! over {
        ($($f:ident),*) => { $(if p.$f.is_some() { base.$f = p.$f.clone(); })* };
    }
    over!(grid, note, gate, vel, octave, transpose, prob, humanize);
    base.lib = None;
    Ok(base)
}

pub fn resolve_pattern(
    p: &Pattern,
    inst: &Instrument,
    ctx: &PitchContext,
) -> Result<ResolvedPattern> {
    let p = merge_lib(p)?;
    let nodes = match (&p.steps, &p.notes) {
        (Some(_), Some(_)) => {
            return Err(Error::Invalid(
                "a pattern has either `steps` or `notes`, not both".into(),
            ));
        }
        (Some(s), None) => notation::parse_steps(s)?,
        (None, Some(n)) => notation::parse_notes(n)?,
        (None, None) => {
            return Err(Error::Invalid(
                "pattern needs `steps`, `notes` or `lib`".into(),
            ));
        }
    };
    let grid = p.grid.unwrap_or(16);
    if !(1..=96).contains(&grid) {
        return Err(Error::Invalid(format!("grid {grid} out of range 1..96")));
    }
    let default_note = match &p.note {
        Some(n) => notation::parse_hit(n)?.pitches,
        None => {
            if inst.is_drum() {
                vec![PitchSpec::Midi(60)]
            } else {
                vec![PitchSpec::Degree {
                    degree: 1,
                    acc: 0,
                    shift: 0,
                }]
            }
        }
    };
    Ok(ResolvedPattern {
        nodes,
        grid,
        gate: p.gate.unwrap_or(inst.default_gate()).clamp(0.02, 1.0),
        vel: p.vel.unwrap_or(1.0).clamp(0.0, 2.0),
        prob: p.prob.unwrap_or(1.0).clamp(0.0, 1.0),
        humanize: p.humanize.unwrap_or(0.0).clamp(0.0, 1.0),
        transpose: p.transpose.unwrap_or(0),
        env: PitchEnv {
            root_pc: ctx.root_pc,
            scale: ctx.scale,
            octave: p.octave.unwrap_or_else(|| inst.default_octave()),
        },
        default_note,
    })
}

/// A timed note.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// Start in samples.
    pub start: u64,
    /// Gate length in samples.
    pub len: u64,
    pub note: f32,
    pub vel: f32,
    pub accent: bool,
    /// Slide (legato glide) into the next note.
    pub slide: bool,
}

/// Which pattern names a track plays in a section slot (`None` = silent).
pub fn play_for(track: &Track, slot: &SectionSlot) -> Option<Vec<String>> {
    if track.play.is_empty() {
        let def = if track.patterns.contains_key("main") {
            "main".to_string()
        } else {
            track.patterns.keys().next()?.clone()
        };
        return Some(vec![def]);
    }
    let lookup = |k: &str| track.play.get(k);
    let r = lookup(&slot.name)
        .or_else(|| lookup(crate::song::base_name(&slot.name)))
        .or_else(|| lookup(slot.kind.as_str()))
        .or_else(|| lookup("*"))?;
    let names: Vec<String> = r.names().into_iter().map(str::to_string).collect();
    if names.iter().all(|n| n == "-" || n.is_empty()) {
        return None;
    }
    Some(names)
}

/// Compile one track into sorted events.
pub fn compile_track(
    song: &Song,
    track: &Track,
    timeline: &[SectionSlot],
    ctx: &PitchContext,
) -> Result<Vec<Event>> {
    let spb = song.seconds_per_bar();
    let mut resolved: BTreeMap<&str, ResolvedPattern> = BTreeMap::new();
    for (name, p) in &track.patterns {
        resolved.insert(name, resolve_pattern(p, &track.instrument, ctx)?);
    }
    let mono = match &track.instrument {
        Instrument::Synth(p) => p.resolve().mono,
        _ => false,
    };
    let track_salt = hash_str(&track.name);
    let mut cycles: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::new();
    let mut pitches = Vec::new();
    for (si, slot) in timeline.iter().enumerate() {
        let Some(names) = play_for(track, slot) else {
            continue;
        };
        let end_bar = slot.bars as f64;
        let mut cursor = 0.0f64;
        let mut i = 0usize;
        while cursor < end_bar - 1e-9 {
            let name = &names[i % names.len()];
            i += 1;
            if name == "-" || name.is_empty() {
                cursor += 1.0;
                continue;
            }
            let rp = &resolved[name.as_str()];
            let cycle = {
                let c = cycles.entry(name.clone()).or_insert(0);
                *c += 1;
                *c - 1
            };
            let step_bars = 1.0 / rp.grid as f64;
            for (ei, ev) in notation::evaluate(&rp.nodes, cycle).into_iter().enumerate() {
                let pos = cursor + ev.start * step_bars;
                if pos >= end_bar - 1e-9 {
                    continue;
                }
                let mut rng = Rng::derive(
                    song.seed,
                    &[track_salt, si as u64, (cursor * 4096.0) as u64, ei as u64],
                );
                let prob = ev.hit.prob.unwrap_or(1.0) * rp.prob;
                if prob < 1.0 && !rng.chance(prob) {
                    continue;
                }
                let dur_bars = (ev.dur * step_bars).min(end_bar - pos);
                // Swing: delay notes on odd sixteenths.
                let abs_bar = slot.start_bar as f64 + pos;
                let pos16 = pos * 16.0;
                let mut t = abs_bar * spb;
                if song.swing > 0.0
                    && (pos16 - pos16.round()).abs() < 1e-6
                    && (pos16.round() as i64) % 2 == 1
                {
                    t += song.swing as f64 / 3.0 * spb / 16.0;
                }
                let mut vel = ev.hit.vel.unwrap_or(0.8) * rp.vel;
                if rp.humanize > 0.0 {
                    t += rng.bipolar() as f64 * rp.humanize as f64 * 0.008;
                    vel *= 1.0 + rng.bipolar() * rp.humanize * 0.15;
                }
                let t = t.max(0.0);
                let dur_secs = dur_bars * spb;
                let gate_secs = if ev.hit.slide {
                    dur_secs + 0.01
                } else {
                    dur_secs * rp.gate as f64
                };
                pitches.clear();
                let specs = if ev.hit.pitches.is_empty() {
                    &rp.default_note
                } else {
                    &ev.hit.pitches
                };
                for s in specs {
                    s.resolve(&rp.env, &mut pitches);
                }
                if mono {
                    pitches.sort_unstable();
                    pitches.truncate(1);
                }
                for &n in pitches.iter() {
                    out.push(Event {
                        start: (t * SR as f64).round() as u64,
                        len: ((gate_secs * SR as f64).round() as u64).max(1),
                        note: (n + rp.transpose).clamp(0, 127) as f32,
                        vel: vel.clamp(0.0, 1.0),
                        accent: ev.hit.accent,
                        slide: ev.hit.slide,
                    });
                }
            }
            cursor += rp.bars().max(step_bars);
        }
    }
    out.sort_by(|a, b| a.start.cmp(&b.start).then(a.note.total_cmp(&b.note)));
    Ok(out)
}

/// An automation lane resolved against the timeline.
#[derive(Debug, Clone)]
pub struct Lane {
    pub param: Param,
    /// Bar ranges (start, len) where the lane is active; `None` = whole song.
    ranges: Option<Vec<(f64, f64)>>,
    points: Vec<(f32, f32)>,
    curve: Curve,
    lfo: Option<crate::song::Lfo>,
    relative: bool,
}

impl Lane {
    pub fn new(a: &Automation, timeline: &[SectionSlot]) -> Self {
        let ranges = a.section.as_ref().map(|key| {
            timeline
                .iter()
                .filter(|s| key_matches(key, &s.name, s.kind))
                .map(|s| (s.start_bar as f64, s.bars as f64))
                .collect()
        });
        let mut points = a.points.clone();
        points.sort_by(|x, y| x.0.total_cmp(&y.0));
        Self {
            param: a.param,
            ranges,
            points,
            curve: a.curve,
            lfo: a.lfo.clone(),
            relative: a.relative,
        }
    }

    /// Value at an absolute bar position, if the lane is active there.
    pub fn value_at(&self, bar: f64) -> Option<f32> {
        let local = match &self.ranges {
            None => bar,
            Some(r) => {
                let &(s, len) = r.iter().find(|(s, len)| bar >= *s && bar < s + len)?;
                if self.relative {
                    (bar - s) / len
                } else {
                    bar - s
                }
            }
        } as f32;
        if let Some(l) = &self.lfo {
            let ph = (local / l.period.max(1e-3)).rem_euclid(1.0);
            let u = match l.shape {
                LfoShape::Sine => 0.5 - 0.5 * (ph * std::f32::consts::TAU).cos(),
                LfoShape::Triangle => 1.0 - (2.0 * ph - 1.0).abs(),
                LfoShape::Saw => ph,
                LfoShape::Square => {
                    if ph < 0.5 {
                        1.0
                    } else {
                        0.0
                    }
                }
            };
            return Some(l.min + (l.max - l.min) * u);
        }
        let pts = &self.points;
        let first = pts.first()?;
        if local <= first.0 {
            return Some(first.1);
        }
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if local < b.0 {
                let x = ((local - a.0) / (b.0 - a.0).max(1e-6)).clamp(0.0, 1.0);
                let y = match self.curve {
                    Curve::Linear => x,
                    Curve::Exp => x * x * x,
                    Curve::Log => 1.0 - (1.0 - x).powi(3),
                    Curve::Smooth => x * x * (3.0 - 2.0 * x),
                    Curve::Step => 0.0,
                };
                return Some(a.1 + (b.1 - a.1) * y);
            }
        }
        Some(pts.last()?.1)
    }
}

/// Evaluate all lanes for a parameter at a bar (later lanes win).
pub fn param_at(lanes: &[Lane], param: Param, bar: f64) -> Option<f32> {
    lanes
        .iter()
        .rev()
        .filter(|l| l.param == param)
        .find_map(|l| l.value_at(bar))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SectionMark {
    pub name: String,
    pub kind: SectionKind,
    pub start_bar: u32,
    pub bars: u32,
    pub start_ms: f64,
    pub end_ms: f64,
}

/// Beat grid for beat-synced cutting. All times in milliseconds from the start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BeatGrid {
    pub bpm: f64,
    pub beat_ms: f64,
    pub bar_ms: f64,
    /// Every beat (quarter note), including downbeats.
    pub beats_ms: Vec<f64>,
    /// Every downbeat (bar start).
    pub bars_ms: Vec<f64>,
    pub sections: Vec<SectionMark>,
    /// Length of the arrangement (without tail).
    pub duration_ms: f64,
}

pub fn beat_grid(song: &Song, timeline: &[SectionSlot]) -> BeatGrid {
    let beat_ms = 60_000.0 / song.bpm as f64;
    let bar_ms = beat_ms * 4.0;
    let bars: u32 = timeline.iter().map(|s| s.bars).sum();
    BeatGrid {
        bpm: song.bpm as f64,
        beat_ms,
        bar_ms,
        beats_ms: (0..bars * 4).map(|b| b as f64 * beat_ms).collect(),
        bars_ms: (0..bars).map(|b| b as f64 * bar_ms).collect(),
        sections: timeline
            .iter()
            .map(|s| SectionMark {
                name: s.name.clone(),
                kind: s.kind,
                start_bar: s.start_bar,
                bars: s.bars,
                start_ms: s.start_bar as f64 * bar_ms,
                end_ms: (s.start_bar + s.bars) as f64 * bar_ms,
            })
            .collect(),
        duration_ms: bars as f64 * bar_ms,
    }
}
