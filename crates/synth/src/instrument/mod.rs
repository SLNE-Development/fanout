//! Instruments: drum voices, the subtractive/FM synth and SFX voices.

pub mod drums;
pub mod synth;

use serde::{Deserialize, Serialize};

pub use drums::{
    ClapParams, CrashParams, HatParams, KickParams, PercKind, PercParams, RideParams, SnareParams,
    TomParams,
};
pub use synth::{FilterType, SynthPatch, SynthPreset};

use crate::sfx::SfxKind;

/// The sound source of a track, tagged by `type`.
// Song data, not a hot path: keeping `SynthPatch` inline keeps construction and serde simple.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Instrument {
    Kick(KickParams),
    Snare(SnareParams),
    Clap(ClapParams),
    Hat(HatParams),
    Ride(RideParams),
    Crash(CrashParams),
    Tom(TomParams),
    Perc(PercParams),
    /// Melodic synth (subtractive or FM) with a `preset` base sound.
    Synth(SynthPatch),
    /// Sound-design effect; each hit plays the effect for the note's length.
    Sfx(SfxParams),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SfxParams {
    pub kind: SfxKind,
}

impl Instrument {
    pub fn is_drum(&self) -> bool {
        !matches!(self, Instrument::Synth(_) | Instrument::Sfx(_))
    }

    pub fn is_kick(&self) -> bool {
        matches!(self, Instrument::Kick(_))
    }

    /// Default octave for scale-degree notes.
    pub fn default_octave(&self) -> i32 {
        match self {
            Instrument::Synth(p) => p.resolve().octave,
            _ => 3,
        }
    }

    /// Default gate (fraction of the step a note sounds).
    pub fn default_gate(&self) -> f32 {
        match self {
            Instrument::Synth(_) => 0.8,
            _ => 1.0,
        }
    }
}

/// A note-on as seen by a voice.
#[derive(Debug, Clone, Copy)]
pub struct NoteOn {
    /// MIDI note (fractional allowed).
    pub note: f32,
    /// 0..1.
    pub vel: f32,
    pub accent: bool,
    /// Gate length in samples.
    pub gate: u32,
    /// Per-voice noise seed.
    pub seed: u64,
}

/// Per-block modulation from automation.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mods {
    pub cutoff: Option<f32>,
    pub resonance: Option<f32>,
}

/// A sounding voice of any instrument.
#[derive(Debug, Clone)]
pub enum Voice {
    Drum(Box<drums::DrumVoice>),
    Synth(Box<synth::SynthVoice>),
    Sfx(Box<crate::sfx::SfxVoice>),
}

impl Voice {
    pub fn new(inst: &Instrument, patch: Option<&synth::Patch>, on: &NoteOn) -> Voice {
        match inst {
            Instrument::Synth(_) => Voice::Synth(Box::new(synth::SynthVoice::new(
                patch.expect("synth tracks carry a resolved patch"),
                on,
            ))),
            Instrument::Sfx(p) => Voice::Sfx(Box::new(crate::sfx::SfxVoice::new(
                p.kind,
                on.gate.max(1) as usize,
                on.vel,
                on.seed,
            ))),
            other => Voice::Drum(Box::new(drums::DrumVoice::new(other, on))),
        }
    }

    /// Render one stereo sample.
    #[inline]
    pub fn next(&mut self, mods: &Mods) -> (f32, f32) {
        match self {
            Voice::Drum(d) => {
                let x = d.tick();
                (x, x)
            }
            Voice::Synth(s) => s.next(mods),
            Voice::Sfx(s) => s.tick(),
        }
    }

    pub fn done(&self) -> bool {
        match self {
            Voice::Drum(d) => d.done(),
            Voice::Synth(s) => s.done(),
            Voice::Sfx(s) => s.done(),
        }
    }

    pub fn is_choking(&self) -> bool {
        match self {
            Voice::Drum(d) => d.is_choking(),
            Voice::Synth(s) => s.is_choking(),
            Voice::Sfx(s) => s.is_choking(),
        }
    }

    /// Fade out quickly (voice stealing / hat choke) without a click.
    pub fn choke(&mut self) {
        match self {
            Voice::Drum(d) => d.choke(),
            Voice::Synth(s) => s.choke(),
            Voice::Sfx(s) => s.choke(),
        }
    }
}
