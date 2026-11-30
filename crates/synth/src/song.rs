//! The song description format (serde JSON, `version: 1`).
//!
//! A [`Song`] is plain data: tempo, key, sections, an arrangement and a list of tracks, each with an
//! instrument (synth patch or drum voice), named patterns, a section → pattern mapping and
//! automation lanes. See `crates/synth/README.md` for the full specification.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::theory::Scale;

pub const FORMAT_VERSION: u32 = 1;

fn version_default() -> u32 {
    FORMAT_VERSION
}
fn default_key() -> String {
    "A".into()
}
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Song {
    /// Format version, currently 1.
    #[serde(default = "version_default")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Tempo in beats per minute (time signature is always 4/4).
    pub bpm: f32,
    /// 0 = straight, 1 = full triplet shuffle. Delays every second grid step.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub swing: f32,
    /// Root of the key: `C`, `F#`, `Eb`, ...
    #[serde(default = "default_key")]
    pub key: String,
    #[serde(default)]
    pub scale: Scale,
    /// Seed for all randomness (probabilities, humanize, noise).
    #[serde(default)]
    pub seed: u64,
    pub sections: Vec<Section>,
    /// Order of section names. Empty = sections in definition order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arrangement: Vec<String>,
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub master: Master,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SectionKind {
    Intro,
    Verse,
    Build,
    Drop,
    Chorus,
    Break,
    Bridge,
    Main,
    Outro,
}

impl SectionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SectionKind::Intro => "intro",
            SectionKind::Verse => "verse",
            SectionKind::Build => "build",
            SectionKind::Drop => "drop",
            SectionKind::Chorus => "chorus",
            SectionKind::Break => "break",
            SectionKind::Bridge => "bridge",
            SectionKind::Main => "main",
            SectionKind::Outro => "outro",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Section {
    /// Unique name; defaults to the kind (`drop`). Use `drop_2` etc. for variants.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub kind: SectionKind,
    pub bars: u32,
}

impl Section {
    pub fn new(kind: SectionKind, bars: u32) -> Self {
        Self {
            name: String::new(),
            kind,
            bars,
        }
    }

    /// The effective name (name or kind).
    pub fn id(&self) -> &str {
        if self.name.is_empty() {
            self.kind.as_str()
        } else {
            &self.name
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub name: String,
    pub instrument: crate::instrument::Instrument,
    /// Gain in dB.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain: f32,
    /// -1 (left) .. 1 (right).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pan: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub mute: bool,
    /// Reverb send 0..1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reverb: f32,
    /// Tempo-synced delay send 0..1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub delay: f32,
    /// Sidechain ducking ("pump") from the kick, 0..1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sidechain: f32,
    /// Insert effects, applied in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fx: Vec<Effect>,
    /// Named patterns.
    pub patterns: BTreeMap<String, Pattern>,
    /// Section name / section kind / `*` → pattern name, list of names (cycled) or `-` (silent).
    /// Empty = pattern `main` (or the only pattern) everywhere.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub play: BTreeMap<String, PlayRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<Automation>,
}

/// One pattern name or a list of pattern names played one after another (looped).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum PlayRef {
    One(String),
    Seq(Vec<String>),
}

impl PlayRef {
    pub fn names(&self) -> Vec<&str> {
        match self {
            PlayRef::One(s) => vec![s.as_str()],
            PlayRef::Seq(v) => v.iter().map(String::as_str).collect(),
        }
    }
}

/// A pattern: either a step string (`steps`), a note mini-notation (`notes`) or a library
/// reference (`lib`), plus playback options. Unset options fall back to the library pattern (if
/// any) and then to defaults.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Pattern {
    /// Step string, e.g. `x...x...x...x...` (see README).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<String>,
    /// Note mini-notation, e.g. `a1 . a1! [c2 e2] ~ .` (see README).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Name of a library pattern, e.g. `kick.four_on_floor`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lib: Option<String>,
    /// Steps per bar (16 = sixteenth notes, 8 = eighths, 4 = quarters, 1 = whole bars).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<u32>,
    /// Note played by `steps` hits on melodic tracks (note, degree or chord token). Default `1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Fraction of the step length a note sounds (0.05..1). Default 0.8 (1.0 for drums).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<f32>,
    /// Velocity multiplier, default 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vel: Option<f32>,
    /// Octave used for scale-degree notes (overrides the instrument default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub octave: Option<i32>,
    /// Semitone transpose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transpose: Option<i32>,
    /// Probability multiplier for every hit (0..1), default 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prob: Option<f32>,
    /// Random timing/velocity variation 0..1 (seeded), default 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub humanize: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Param {
    /// Filter cutoff 0..1 (0 = 20 Hz, 0.5 ≈ 630 Hz, 1 = 20 kHz).
    Cutoff,
    /// Filter resonance 0..1.
    Resonance,
    /// Track volume multiplier 0..1 (1 = unchanged).
    Volume,
    /// Pan -1..1.
    Pan,
    /// Reverb send 0..1.
    Reverb,
    /// Delay send 0..1.
    Delay,
    /// Extra saturation 0..1.
    Drive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    #[default]
    Linear,
    /// Slow start, fast end (good for filter rises).
    Exp,
    /// Fast start, slow end.
    Log,
    /// S-curve.
    Smooth,
    /// Hold each value until the next point.
    Step,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LfoShape {
    #[default]
    Sine,
    Triangle,
    Saw,
    Square,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Lfo {
    /// Period in bars (0.25 = one beat).
    pub period: f32,
    pub min: f32,
    pub max: f32,
    #[serde(default)]
    pub shape: LfoShape,
}

/// An automation lane. Either breakpoints (`points`, `[bar, value]` pairs) or an `lfo`.
/// With `section` set, positions are relative to the start of every instance of that section
/// (matched by name, base name or kind) and the lane only acts inside it; otherwise positions are
/// absolute bars of the arrangement. With `relative: true`, positions are fractions 0..1 of the
/// section length (robust when sections are resized by length fitting).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Automation {
    pub param: Param,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<(f32, f32)>,
    #[serde(default)]
    pub curve: Curve,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lfo: Option<Lfo>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub relative: bool,
}

/// Insert effect on a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect {
    /// Saturation. amount 0..1.
    Drive {
        amount: f32,
        #[serde(default = "one")]
        mix: f32,
    },
    /// Bit crusher: bits 2..16, rate = sample-and-hold factor 1..32.
    Crush {
        #[serde(default = "eight")]
        bits: f32,
        #[serde(default = "one")]
        rate: f32,
        #[serde(default = "one")]
        mix: f32,
    },
    /// Stereo chorus. rate in Hz, depth 0..1.
    Chorus {
        #[serde(default = "chorus_rate")]
        rate: f32,
        #[serde(default = "half")]
        depth: f32,
        #[serde(default = "half")]
        mix: f32,
    },
    /// Tempo-synced ping-pong delay. time is a note value: `1/8`, `3/16`, `1/4d`, `1/8t`.
    Delay {
        #[serde(default = "delay_time")]
        time: String,
        #[serde(default = "delay_fb")]
        feedback: f32,
        #[serde(default = "delay_mix")]
        mix: f32,
    },
    /// Insert reverb. size and damp 0..1.
    Reverb {
        #[serde(default = "half")]
        size: f32,
        #[serde(default = "half")]
        damp: f32,
        #[serde(default = "delay_mix")]
        mix: f32,
    },
    /// Static low-pass filter. cutoff 0..1, resonance 0..1.
    Lowpass {
        cutoff: f32,
        #[serde(default)]
        resonance: f32,
    },
    /// Static high-pass filter.
    Highpass {
        cutoff: f32,
        #[serde(default)]
        resonance: f32,
    },
    /// Track compressor. threshold in dBFS, ratio >= 1.
    Compressor {
        #[serde(default = "comp_thr")]
        threshold: f32,
        #[serde(default = "comp_ratio")]
        ratio: f32,
    },
}

fn one() -> f32 {
    1.0
}
fn half() -> f32 {
    0.5
}
fn eight() -> f32 {
    8.0
}
fn chorus_rate() -> f32 {
    0.8
}
fn delay_time() -> String {
    "3/16".into()
}
fn delay_fb() -> f32 {
    0.35
}
fn delay_mix() -> f32 {
    0.25
}
fn comp_thr() -> f32 {
    -18.0
}
fn comp_ratio() -> f32 {
    3.0
}

/// Master bus and send effects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Master {
    /// Target integrated loudness in LUFS (default -14).
    pub lufs: f32,
    /// Peak ceiling in dBFS (default -1).
    pub ceiling: f32,
    /// Glue compressor amount 0..1 (default 0.4).
    pub glue: f32,
    /// Send reverb size 0..1.
    pub reverb_size: f32,
    /// Send reverb damping 0..1.
    pub reverb_damp: f32,
    /// Send delay note value.
    pub delay_time: String,
    /// Send delay feedback 0..0.95.
    pub delay_feedback: f32,
    /// Sidechain release as a fraction of a beat (default 0.6).
    pub pump_release: f32,
}

impl Default for Master {
    fn default() -> Self {
        Self {
            lufs: -14.0,
            ceiling: -1.0,
            glue: 0.4,
            reverb_size: 0.7,
            reverb_damp: 0.5,
            delay_time: "3/16".into(),
            delay_feedback: 0.35,
            pump_release: 0.6,
        }
    }
}

/// One section instance on the timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionSlot {
    pub name: String,
    pub kind: SectionKind,
    pub start_bar: u32,
    pub bars: u32,
}

/// Strip a trailing `_<digits>` suffix (`drop_2` → `drop`).
pub fn base_name(name: &str) -> &str {
    if let Some(i) = name.rfind('_') {
        let tail = &name[i + 1..];
        if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) {
            return &name[..i];
        }
    }
    name
}

/// Whether a key (from `play` or `automation.section`) addresses a section slot.
pub fn key_matches(key: &str, name: &str, kind: SectionKind) -> bool {
    key == name || key == base_name(name) || key == kind.as_str()
}

impl Song {
    pub fn from_json(s: &str) -> Result<Song> {
        let song: Song = serde_json::from_str(s).map_err(|e| Error::Parse(e.to_string()))?;
        song.validate()?;
        Ok(song)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("song serializes")
    }

    pub fn seconds_per_bar(&self) -> f64 {
        4.0 * 60.0 / self.bpm as f64
    }

    /// The arrangement as section instances with start bars.
    pub fn timeline(&self) -> Result<Vec<SectionSlot>> {
        let mut out = Vec::new();
        let mut bar = 0;
        let names: Vec<&str> = if self.arrangement.is_empty() {
            self.sections.iter().map(Section::id).collect()
        } else {
            self.arrangement.iter().map(String::as_str).collect()
        };
        for n in names {
            let sec = self.sections.iter().find(|s| s.id() == n).ok_or_else(|| {
                Error::Invalid(format!("arrangement references unknown section `{n}`"))
            })?;
            out.push(SectionSlot {
                name: sec.id().to_string(),
                kind: sec.kind,
                start_bar: bar,
                bars: sec.bars,
            });
            bar += sec.bars;
        }
        Ok(out)
    }

    pub fn total_bars(&self) -> u32 {
        self.timeline()
            .map(|t| t.iter().map(|s| s.bars).sum())
            .unwrap_or(0)
    }

    /// Duration of the arrangement in seconds.
    pub fn duration_secs(&self) -> f64 {
        self.total_bars() as f64 * self.seconds_per_bar()
    }

    /// Check the song for errors that would prevent rendering.
    pub fn validate(&self) -> Result<()> {
        if self.version != FORMAT_VERSION {
            return Err(Error::Invalid(format!(
                "unsupported version {} (expected {FORMAT_VERSION})",
                self.version
            )));
        }
        if !(20.0..=400.0).contains(&self.bpm) {
            return Err(Error::Invalid(format!(
                "bpm {} out of range 20..400",
                self.bpm
            )));
        }
        if !(0.0..=1.0).contains(&self.swing) {
            return Err(Error::Invalid("swing must be within 0..1".into()));
        }
        if crate::theory::parse_pitch_class(&self.key).is_none() {
            return Err(Error::Invalid(format!("invalid key `{}`", self.key)));
        }
        if self.sections.is_empty() {
            return Err(Error::Invalid("song has no sections".into()));
        }
        let mut seen = std::collections::BTreeSet::new();
        for s in &self.sections {
            if s.bars == 0 || s.bars > 512 {
                return Err(Error::Invalid(format!(
                    "section `{}` must have 1..512 bars",
                    s.id()
                )));
            }
            if !seen.insert(s.id().to_string()) {
                return Err(Error::Invalid(format!(
                    "duplicate section name `{}`",
                    s.id()
                )));
            }
        }
        let timeline = self.timeline()?;
        let total: u32 = timeline.iter().map(|s| s.bars).sum();
        if total > 2048 {
            return Err(Error::Invalid("song is longer than 2048 bars".into()));
        }
        let mut names = std::collections::BTreeSet::new();
        for t in &self.tracks {
            if !names.insert(t.name.as_str()) {
                return Err(Error::Invalid(format!("duplicate track name `{}`", t.name)));
            }
            if t.patterns.is_empty() {
                return Err(Error::Invalid(format!(
                    "track `{}` has no patterns",
                    t.name
                )));
            }
            for (key, r) in &t.play {
                for n in r.names() {
                    if n != "-" && !t.patterns.contains_key(n) {
                        return Err(Error::Invalid(format!(
                            "track `{}`: play `{key}` references unknown pattern `{n}`",
                            t.name
                        )));
                    }
                }
            }
            for a in &t.automation {
                if a.points.is_empty() && a.lfo.is_none() {
                    return Err(Error::Invalid(format!(
                        "track `{}`: automation needs points or lfo",
                        t.name
                    )));
                }
            }
            for fx in &t.fx {
                if let Effect::Delay { time, .. } = fx {
                    crate::dsp::fx::parse_note_value(time)?;
                }
            }
        }
        crate::dsp::fx::parse_note_value(&self.master.delay_time)?;
        // Compile every pattern once so notation errors surface early with context.
        let ctx = crate::sequence::PitchContext::new(self)?;
        for t in &self.tracks {
            for (name, p) in &t.patterns {
                crate::sequence::resolve_pattern(p, &t.instrument, &ctx).map_err(|e| {
                    Error::Invalid(format!("track `{}` pattern `{name}`: {e}", t.name))
                })?;
            }
        }
        Ok(())
    }
}
