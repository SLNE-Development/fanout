//! Melodic synth: polyBLEP oscillators with unison, sub and noise, 2-op FM, SVF or ladder filter
//! with its own envelope, ADSR amp, glide/slide and 303-style accent.

use serde::{Deserialize, Serialize};

use super::{Mods, NoteOn};
use crate::dsp::env::Adsr;
use crate::dsp::filter::{Ladder, Svf};
use crate::dsp::osc::{Osc, Wave, sin2pi};
use crate::dsp::{SR, cutoff_hz, db_to_gain, saturate};
use crate::rng::{Noise, Rng};
use crate::theory::midi_to_hz;

/// Base sounds for the synth. Every patch field left unset comes from the preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SynthPreset {
    /// Plain saw through a low-pass.
    #[default]
    Basic,
    /// 303-style acid bass: ladder filter, high resonance, slide and accent.
    Acid,
    /// Punchy saw/square bass with sub.
    Bass,
    /// Detuned "reese" bass (drum & bass).
    Reese,
    /// 808-style sine sub bass with drive and glide.
    Sub,
    /// Slow, wide detuned supersaw pad.
    Pad,
    /// Plucked synth (short filter envelope).
    Pluck,
    /// Short chord stab (house / techno).
    Stab,
    /// Lead synth.
    Lead,
    /// Short pulse arp sound.
    Arp,
    /// FM electric piano / keys.
    Keys,
    /// FM bell.
    Bell,
    /// Bright big supersaw.
    Supersaw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum FilterType {
    /// 12 dB state-variable low-pass.
    #[default]
    Lowpass,
    /// 24 dB ladder low-pass (fat, resonant).
    Ladder,
    Highpass,
    Bandpass,
}

/// Synth patch. All fields are optional overrides of the chosen `preset`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SynthPatch {
    #[serde(default)]
    pub preset: SynthPreset,
    /// Main oscillator waveform.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub osc: Option<Wave>,
    /// Second oscillator waveform (mixed with `osc2_level`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub osc2: Option<Wave>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub osc2_level: Option<f32>,
    /// Second oscillator offset in semitones (fractions = fine detune, 12 = octave).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub osc2_detune: Option<f32>,
    /// Pulse width 0.05..0.95 for `pulse`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pw: Option<f32>,
    /// Unison voices 1..7.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unison: Option<u32>,
    /// Unison detune in cents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detune: Option<f32>,
    /// Unison stereo spread 0..1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spread: Option<f32>,
    /// Sub oscillator (one octave down, sine) level 0..1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<f32>,
    /// Noise level 0..1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<f32>,
    /// FM modulator frequency ratio (osc = fm).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fm_ratio: Option<f32>,
    /// FM modulation index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fm_index: Option<f32>,
    /// FM index decay time in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fm_decay: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<FilterType>,
    /// Cutoff 0..1 (0.3 ≈ 160 Hz, 0.5 ≈ 630 Hz, 0.7 ≈ 2.5 kHz, 0.85 ≈ 7 kHz).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutoff: Option<f32>,
    /// Resonance 0..1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resonance: Option<f32>,
    /// Filter envelope depth (cutoff units, 0.1 ≈ one octave).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_amount: Option<f32>,
    /// Keyboard tracking of the cutoff 0..1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_track: Option<f32>,
    /// Amp envelope (seconds, sustain 0..1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decay: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sustain: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<f32>,
    /// Filter envelope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub f_attack: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub f_decay: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub f_sustain: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub f_release: Option<f32>,
    /// Slide / portamento time in seconds (used by `^` slides).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glide: Option<f32>,
    /// Monophonic (one voice, legato slides).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mono: Option<bool>,
    /// Accent strength 0..1 (`!` notes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<f32>,
    /// Voice saturation 0..1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive: Option<f32>,
    /// Vibrato depth in semitones (5.5 Hz).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vibrato: Option<f32>,
    /// Octave for scale-degree notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub octave: Option<i32>,
    /// Level trim in dB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<f32>,
}

/// A fully resolved patch.
#[derive(Debug, Clone, PartialEq)]
pub struct Patch {
    pub osc: Wave,
    pub osc2: Wave,
    pub osc2_level: f32,
    pub osc2_detune: f32,
    pub pw: f32,
    pub unison: u32,
    pub detune: f32,
    pub spread: f32,
    pub sub: f32,
    pub noise: f32,
    pub fm_ratio: f32,
    pub fm_index: f32,
    pub fm_decay: f32,
    pub filter: FilterType,
    pub cutoff: f32,
    pub resonance: f32,
    pub env_amount: f32,
    pub key_track: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub f_attack: f32,
    pub f_decay: f32,
    pub f_sustain: f32,
    pub f_release: f32,
    pub glide: f32,
    pub mono: bool,
    pub accent: f32,
    pub drive: f32,
    pub vibrato: f32,
    pub octave: i32,
    pub level: f32,
}

impl Patch {
    fn base() -> Patch {
        Patch {
            osc: Wave::Saw,
            osc2: Wave::Saw,
            osc2_level: 0.0,
            osc2_detune: 0.0,
            pw: 0.5,
            unison: 1,
            detune: 0.0,
            spread: 0.0,
            sub: 0.0,
            noise: 0.0,
            fm_ratio: 1.0,
            fm_index: 0.0,
            fm_decay: 0.5,
            filter: FilterType::Lowpass,
            cutoff: 0.6,
            resonance: 0.1,
            env_amount: 0.2,
            key_track: 0.3,
            attack: 0.005,
            decay: 0.3,
            sustain: 0.7,
            release: 0.2,
            f_attack: 0.002,
            f_decay: 0.3,
            f_sustain: 0.0,
            f_release: 0.3,
            glide: 0.06,
            mono: false,
            accent: 0.5,
            drive: 0.0,
            vibrato: 0.0,
            octave: 4,
            level: 0.0,
        }
    }

    pub fn preset(p: SynthPreset) -> Patch {
        let b = Patch::base();
        match p {
            SynthPreset::Basic => b,
            SynthPreset::Acid => Patch {
                filter: FilterType::Ladder,
                cutoff: 0.3,
                resonance: 0.78,
                env_amount: 0.36,
                key_track: 0.2,
                f_decay: 0.2,
                attack: 0.002,
                decay: 0.4,
                sustain: 0.85,
                release: 0.025,
                glide: 0.07,
                mono: true,
                accent: 0.8,
                drive: 0.35,
                octave: 2,
                level: -2.0,
                ..b
            },
            SynthPreset::Bass => Patch {
                osc2: Wave::Square,
                osc2_level: 0.5,
                osc2_detune: 0.08,
                sub: 0.6,
                filter: FilterType::Ladder,
                cutoff: 0.36,
                resonance: 0.15,
                env_amount: 0.18,
                f_decay: 0.25,
                attack: 0.003,
                decay: 0.25,
                sustain: 0.85,
                release: 0.06,
                mono: true,
                glide: 0.04,
                drive: 0.15,
                octave: 1,
                level: -1.0,
                ..b
            },
            SynthPreset::Reese => Patch {
                osc2_level: 1.0,
                osc2_detune: 0.12,
                unison: 3,
                detune: 16.0,
                spread: 0.3,
                sub: 0.5,
                filter: FilterType::Ladder,
                cutoff: 0.42,
                resonance: 0.2,
                env_amount: 0.05,
                attack: 0.01,
                sustain: 1.0,
                release: 0.12,
                mono: true,
                glide: 0.05,
                drive: 0.3,
                octave: 1,
                level: -4.0,
                ..b
            },
            SynthPreset::Sub => Patch {
                osc: Wave::Sine,
                cutoff: 1.0,
                resonance: 0.0,
                env_amount: 0.0,
                key_track: 0.0,
                attack: 0.003,
                decay: 1.4,
                sustain: 0.35,
                release: 0.12,
                glide: 0.09,
                mono: true,
                drive: 0.35,
                octave: 1,
                level: 0.0,
                ..b
            },
            SynthPreset::Pad => Patch {
                unison: 5,
                detune: 20.0,
                spread: 0.9,
                osc2_level: 0.0,
                osc2_detune: 12.0,
                cutoff: 0.55,
                resonance: 0.12,
                env_amount: 0.1,
                f_attack: 1.5,
                f_decay: 2.0,
                f_sustain: 0.5,
                f_release: 2.0,
                attack: 1.0,
                decay: 1.0,
                sustain: 0.85,
                release: 1.8,
                octave: 3,
                level: -7.0,
                ..b
            },
            SynthPreset::Pluck => Patch {
                osc2: Wave::Square,
                osc2_level: 0.5,
                osc2_detune: 0.07,
                cutoff: 0.34,
                resonance: 0.25,
                env_amount: 0.42,
                f_decay: 0.22,
                attack: 0.002,
                decay: 0.45,
                sustain: 0.0,
                release: 0.25,
                octave: 4,
                level: -3.0,
                ..b
            },
            SynthPreset::Stab => Patch {
                unison: 3,
                detune: 14.0,
                spread: 0.6,
                cutoff: 0.42,
                resonance: 0.3,
                env_amount: 0.35,
                f_decay: 0.15,
                attack: 0.002,
                decay: 0.28,
                sustain: 0.0,
                release: 0.15,
                octave: 3,
                level: -6.0,
                ..b
            },
            SynthPreset::Lead => Patch {
                osc2_level: 0.7,
                osc2_detune: 0.1,
                cutoff: 0.62,
                resonance: 0.2,
                env_amount: 0.2,
                attack: 0.01,
                decay: 0.3,
                sustain: 0.7,
                release: 0.2,
                glide: 0.04,
                vibrato: 0.08,
                octave: 4,
                level: -4.0,
                ..b
            },
            SynthPreset::Arp => Patch {
                osc: Wave::Pulse,
                pw: 0.3,
                cutoff: 0.45,
                resonance: 0.35,
                env_amount: 0.3,
                f_decay: 0.12,
                attack: 0.001,
                decay: 0.18,
                sustain: 0.0,
                release: 0.12,
                octave: 4,
                level: -4.0,
                ..b
            },
            SynthPreset::Keys => Patch {
                osc: Wave::Fm,
                fm_ratio: 1.0,
                fm_index: 1.6,
                fm_decay: 0.7,
                osc2: Wave::Sine,
                osc2_level: 0.3,
                osc2_detune: 12.03,
                cutoff: 0.8,
                resonance: 0.0,
                env_amount: 0.0,
                attack: 0.003,
                decay: 1.6,
                sustain: 0.25,
                release: 0.35,
                octave: 4,
                level: -3.0,
                ..b
            },
            SynthPreset::Bell => Patch {
                osc: Wave::Fm,
                fm_ratio: 3.5,
                fm_index: 2.5,
                fm_decay: 1.2,
                cutoff: 0.9,
                resonance: 0.0,
                env_amount: 0.0,
                attack: 0.001,
                decay: 2.5,
                sustain: 0.0,
                release: 1.5,
                octave: 5,
                level: -6.0,
                ..b
            },
            SynthPreset::Supersaw => Patch {
                unison: 7,
                detune: 28.0,
                spread: 1.0,
                cutoff: 0.7,
                resonance: 0.1,
                env_amount: 0.1,
                attack: 0.01,
                decay: 0.5,
                sustain: 0.8,
                release: 0.3,
                octave: 4,
                level: -8.0,
                ..b
            },
        }
    }
}

impl SynthPatch {
    pub fn preset(p: SynthPreset) -> Self {
        Self {
            preset: p,
            ..Default::default()
        }
    }

    /// Merge the overrides into the preset.
    pub fn resolve(&self) -> Patch {
        let mut p = Patch::preset(self.preset);
        macro_rules! set {
            ($($f:ident),*) => { $(if let Some(v) = self.$f { p.$f = v; })* };
        }
        set!(
            osc,
            osc2,
            osc2_level,
            osc2_detune,
            pw,
            unison,
            detune,
            spread,
            sub,
            noise,
            fm_ratio,
            fm_index,
            fm_decay,
            filter,
            cutoff,
            resonance,
            env_amount,
            key_track,
            attack,
            decay,
            sustain,
            release,
            f_attack,
            f_decay,
            f_sustain,
            f_release,
            glide,
            mono,
            accent,
            drive,
            vibrato,
            octave,
            level
        );
        p.unison = p.unison.clamp(1, 7);
        p
    }
}

const CONTROL: u32 = 16;

#[derive(Debug, Clone)]
pub struct SynthVoice {
    p: Patch,
    oscs: Vec<(Osc, Osc, f32, (f32, f32))>, // (osc1, osc2, detune semitones, pan gains)
    sub: Osc,
    fm_car: f32,
    fm_mod: f32,
    noise: Noise,
    amp: Adsr,
    fenv: Adsr,
    filt: [Svf; 2],
    ladder: [Ladder; 2],
    note: f32,
    target: f32,
    glide_coef: f32,
    vel: f32,
    accent: f32,
    gate_left: u32,
    counter: u32,
    t: u32,
    dts: Vec<(f32, f32)>,
    sub_dt: f32,
    fm_dt: (f32, f32),
    fm_env: f32,
    fm_coef: f32,
    choke: f32,
    choking: bool,
    gain: f32,
    stereo: bool,
    /// Low-pass fully open: skip the filter.
    bypass: bool,
}

impl SynthVoice {
    pub fn new(p: &Patch, on: &NoteOn) -> Self {
        let mut rng = Rng::new(on.seed);
        let n = p.unison as usize;
        let mut oscs = Vec::with_capacity(n);
        for i in 0..n {
            let (det, pan) = if n == 1 {
                (0.0, 0.0)
            } else {
                let x = i as f32 / (n - 1) as f32 * 2.0 - 1.0;
                (x * p.detune / 100.0, x * p.spread)
            };
            // Random start phases for unison, fixed phase 0 for a single oscillator (punchy).
            let (ph1, ph2) = if n > 1 {
                (rng.next_f32(), rng.next_f32())
            } else {
                (0.0, rng.next_f32())
            };
            oscs.push((
                Osc::with_phase(ph1),
                Osc::with_phase(ph2),
                det,
                crate::dsp::pan_gains(pan),
            ));
        }
        let mut amp = Adsr::new(p.attack, p.decay, p.sustain, p.release);
        amp.gate_on();
        let acc = if on.accent { p.accent } else { 0.0 };
        let mut fenv = Adsr::new(
            p.f_attack,
            p.f_decay * (1.0 - 0.4 * acc),
            p.f_sustain,
            p.f_release,
        );
        fenv.gate_on();
        let stereo = n > 1 && p.spread > 0.0;
        let mut v = Self {
            oscs,
            sub: Osc::default(),
            fm_car: 0.0,
            fm_mod: 0.0,
            noise: Noise::new(on.seed ^ 0xABCD),
            amp,
            fenv,
            filt: [Svf::default(), Svf::default()],
            ladder: [Ladder::default(), Ladder::default()],
            note: on.note,
            target: on.note,
            glide_coef: crate::dsp::coef(p.glide.max(0.001) / 3.0 * SR / CONTROL as f32 / SR),
            vel: on.vel,
            accent: acc,
            gate_left: on.gate.max(1),
            counter: 0,
            t: 0,
            dts: vec![(0.0, 0.0); n],
            sub_dt: 0.0,
            fm_dt: (0.0, 0.0),
            fm_env: 1.0,
            fm_coef: (-4.6 / (p.fm_decay.max(0.01) * SR)).exp(),
            choke: 1.0,
            choking: false,
            gain: db_to_gain(p.level) / (n as f32).sqrt() * 0.5,
            stereo,
            bypass: false,
            p: p.clone(),
        };
        v.control();
        v
    }

    /// Legato: slide to a new note without retriggering the envelopes.
    pub fn slide_to(&mut self, on: &NoteOn) {
        self.target = on.note;
        self.gate_left = on.gate.max(1);
        self.vel = on.vel;
        self.accent = if on.accent { self.p.accent } else { 0.0 };
    }

    /// Retrigger (mono voice, no slide): jump pitch, restart envelopes from the current level.
    pub fn retrigger(&mut self, on: &NoteOn) {
        self.note = on.note;
        self.target = on.note;
        self.gate_left = on.gate.max(1);
        self.vel = on.vel;
        self.accent = if on.accent { self.p.accent } else { 0.0 };
        self.amp.gate_on();
        self.fenv = Adsr::new(
            self.p.f_attack,
            self.p.f_decay * (1.0 - 0.4 * self.accent),
            self.p.f_sustain,
            self.p.f_release,
        );
        self.fenv.gate_on();
        self.fm_env = 1.0;
        self.choking = false;
        self.choke = 1.0;
        self.t = 0;
        self.control();
    }

    pub fn gate_open(&self) -> bool {
        self.gate_left > 0
    }

    pub fn done(&self) -> bool {
        (self.amp.is_idle() && self.t > 0) || (self.choking && self.choke <= 0.0)
    }

    pub fn is_choking(&self) -> bool {
        self.choking
    }

    pub fn choke(&mut self) {
        self.choking = true;
    }

    fn control(&mut self) {
        self.note = self.target + (self.note - self.target) * self.glide_coef;
        let vib = if self.p.vibrato > 0.0 {
            let t = self.t as f32 / SR;
            // Vibrato fades in over 0.4 s.
            self.p.vibrato * sin2pi(t * 5.5) * (t / 0.4).min(1.0)
        } else {
            0.0
        };
        let base = self.note + vib;
        for (i, o) in self.oscs.iter().enumerate() {
            let f1 = midi_to_hz(base + o.2);
            let f2 = midi_to_hz(base + o.2 + self.p.osc2_detune);
            self.dts[i] = (f1 / SR, f2 / SR);
        }
        self.sub_dt = midi_to_hz(base - 12.0) / SR;
        let fc = midi_to_hz(base);
        self.fm_dt = (fc / SR, fc * self.p.fm_ratio / SR);
    }

    fn filter_cutoff(&self, mods: &Mods, fenv: f32) -> (f32, f32) {
        let base = mods.cutoff.unwrap_or(self.p.cutoff);
        let res = mods.resonance.unwrap_or(self.p.resonance);
        let env_amt = self.p.env_amount + self.accent * 0.25;
        let kt = self.p.key_track * (self.note - 60.0) / 12.0 * 0.1;
        let velm = (self.vel - 0.8) * 0.08;
        let norm = base + env_amt * fenv + kt + velm;
        (
            cutoff_hz(norm).min(SR * 0.45),
            (res + self.accent * 0.1).min(1.0),
        )
    }

    #[inline]
    pub fn next(&mut self, mods: &Mods) -> (f32, f32) {
        if self.counter == 0 {
            self.control();
            let fe = self.fenv.level;
            let (hz, res) = self.filter_cutoff(mods, fe);
            self.bypass = lowpass_open(self.p.filter, hz, res);
            for i in 0..2 {
                match self.p.filter {
                    FilterType::Ladder => self.ladder[i].set(hz, res),
                    _ => self.filt[i].set(hz, res),
                }
            }
            self.counter = CONTROL;
        }
        self.counter -= 1;
        self.t += 1;
        if self.gate_left > 0 {
            self.gate_left -= 1;
            if self.gate_left == 0 {
                self.amp.gate_off();
                self.fenv.gate_off();
            }
        }
        self.fenv.tick();
        let a = self.amp.tick();

        let p = &self.p;
        let mut l = 0.0;
        let mut r = 0.0;
        if p.osc == Wave::Fm {
            let m = sin2pi(self.fm_mod);
            let idx = p.fm_index * self.fm_env * (0.6 + 0.6 * self.vel);
            let c = sin2pi((self.fm_car + idx * m * 0.25).rem_euclid(1.0));
            self.fm_car += self.fm_dt.0;
            self.fm_mod += self.fm_dt.1;
            if self.fm_car >= 1.0 {
                self.fm_car -= 1.0;
            }
            if self.fm_mod >= 1.0 {
                self.fm_mod -= 1.0;
            }
            self.fm_env *= self.fm_coef;
            l += c;
            r += c;
        }
        for (i, o) in self.oscs.iter_mut().enumerate() {
            let (dt1, dt2) = self.dts[i];
            let mut s = if p.osc == Wave::Fm {
                o.0.advance(dt1);
                0.0
            } else {
                o.0.next(p.osc, dt1, p.pw, &mut self.noise)
            };
            if p.osc2_level > 0.0 {
                s += o.1.next(p.osc2, dt2, p.pw, &mut self.noise) * p.osc2_level;
            }
            if self.stereo {
                let (gl, gr) = o.3;
                l += s * gl;
                r += s * gr;
            } else {
                l += s;
                r += s;
            }
        }
        let sq = (self.oscs.len() as f32).sqrt();
        if p.sub > 0.0 {
            let s = self.sub.next(Wave::Sine, self.sub_dt, 0.5, &mut self.noise) * p.sub * sq;
            l += s;
            r += s;
        }
        if p.noise > 0.0 {
            let n = self.noise.tick() * p.noise * sq;
            l += n;
            r += n;
        }
        let (l, r) = match p.filter {
            _ if self.bypass => (l, r),
            FilterType::Ladder => {
                let fl = self.ladder[0].process(l * 0.5) * 2.0;
                let fr = if self.stereo {
                    self.ladder[1].process(r * 0.5) * 2.0
                } else {
                    fl
                };
                (fl, fr)
            }
            ft => {
                let f = |svf: &mut Svf, x: f32| {
                    let o = svf.process(x);
                    match ft {
                        FilterType::Highpass => o.hp,
                        FilterType::Bandpass => o.bp,
                        _ => o.lp,
                    }
                };
                let fl = f(&mut self.filt[0], l);
                let fr = if self.stereo {
                    f(&mut self.filt[1], r)
                } else {
                    fl
                };
                (fl, fr)
            }
        };
        if self.choking {
            self.choke = (self.choke - 1.0 / (0.004 * SR)).max(0.0);
        }
        let vel = self.vel * (1.0 + self.accent * 0.45);
        let g = a * vel * self.gain * self.choke;
        if p.drive > 0.0 {
            (
                saturate(l * g * 2.0, p.drive) * 0.5,
                saturate(r * g * 2.0, p.drive) * 0.5,
            )
        } else {
            (l * g, r * g)
        }
    }
}

/// A low-pass this open (and without resonance) is inaudible, so it can be skipped.
fn lowpass_open(f: FilterType, hz: f32, res: f32) -> bool {
    f == FilterType::Lowpass && hz >= 19_000.0 && res < 0.05
}
