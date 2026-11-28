//! Synthesised drum voices (no samples).

use serde::{Deserialize, Serialize};

use super::{Instrument, NoteOn};
use crate::dsp::env::Decay;
use crate::dsp::filter::Svf;
use crate::dsp::osc::{Osc, Wave, sin2pi};
use crate::dsp::{SR, saturate};
use crate::rng::Noise;

macro_rules! params {
    ($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $field:ident : $ty:ty = $def:expr),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[serde(default, deny_unknown_fields)]
        pub struct $name { $($(#[$fm])* pub $field: $ty),* }
        impl Default for $name {
            fn default() -> Self { Self { $($field: $def),* } }
        }
    };
}

params!(
    /// Kick: pitch-enveloped sine with click and drive.
    KickParams {
        /// Base pitch in Hz (40..70 typical).
        tune: f32 = 50.0,
        /// Pitch envelope depth in semitones.
        pitch: f32 = 30.0,
        /// Pitch envelope time in seconds.
        pitch_decay: f32 = 0.045,
        /// Amplitude decay in seconds.
        decay: f32 = 0.45,
        /// Click / beater amount 0..1.
        click: f32 = 0.5,
        /// Saturation 0..1.
        drive: f32 = 0.2,
    }
);

params!(
    /// Snare: tuned body + filtered noise.
    SnareParams {
        tune: f32 = 185.0,
        /// Body vs. noise balance 0..1 (1 = all body).
        tone: f32 = 0.4,
        decay: f32 = 0.2,
        /// Noise brightness 0..1.
        snap: f32 = 0.6,
    }
);

params!(
    /// Hand clap: several noise bursts + tail.
    ClapParams {
        /// Band-pass centre in Hz.
        tone: f32 = 1200.0,
        decay: f32 = 0.25,
        /// Number of bursts (1..6).
        claps: u32 = 3,
        /// Gap between bursts in seconds.
        spread: f32 = 0.011,
    }
);

params!(
    /// Hi-hat: metallic square cluster + noise.
    HatParams {
        open: bool = false,
        /// Decay in seconds (default 0.05 closed / 0.35 open when 0).
        decay: f32 = 0.0,
        /// Brightness 0..1.
        tone: f32 = 0.6,
        /// Metallic vs. noise 0..1.
        metal: f32 = 0.5,
    }
);

params!(
    /// Ride cymbal.
    RideParams {
        decay: f32 = 1.4,
        tone: f32 = 0.5,
        /// Bell amount 0..1.
        bell: f32 = 0.3,
    }
);

params!(
    /// Crash cymbal.
    CrashParams {
        decay: f32 = 1.8,
        tone: f32 = 0.6,
    }
);

params!(
    /// Tom: pitch-enveloped sine.
    TomParams {
        tune: f32 = 110.0,
        decay: f32 = 0.35,
        /// Pitch drop in semitones.
        pitch: f32 = 7.0,
    }
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PercKind {
    #[default]
    Rim,
    Cowbell,
    Shaker,
    Clave,
    Conga,
    Snap,
}

params!(
    /// Small percussion.
    PercParams {
        kind: PercKind = PercKind::Rim,
        /// Pitch offset in semitones.
        pitch: f32 = 0.0,
        /// Decay multiplier (1 = default).
        decay: f32 = 1.0,
    }
);

/// 808-style metallic partials (Hz).
const METAL: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

#[derive(Debug, Clone)]
enum Kind {
    Kick {
        p: KickParams,
        phase: f32,
        click_env: Decay,
    },
    Snare {
        p: SnareParams,
        body: [Osc; 2],
        body_env: Decay,
        hp: Svf,
        lp: Svf,
    },
    Clap {
        p: ClapParams,
        bp: Svf,
    },
    Metal {
        oscs: [Osc; 6],
        freq_scale: f32,
        metal: f32,
        bp: Svf,
        hp: Svf,
        bell: f32,
        bell_osc: [Osc; 2],
    },
    Tom {
        p: TomParams,
        phase: f32,
        lp: Svf,
    },
    Perc {
        kind: PercKind,
        oscs: [Osc; 2],
        freq: f32,
        f: Svf,
    },
}

#[derive(Debug, Clone)]
pub struct DrumVoice {
    kind: Kind,
    t: u32,
    amp: Decay,
    vel: f32,
    ratio: f32,
    noise: Noise,
    choke: f32,
    choking: bool,
    level: f32,
}

impl DrumVoice {
    pub fn new(inst: &Instrument, on: &NoteOn) -> Self {
        let ratio = ((on.note - 60.0) / 12.0).exp2();
        let vel = (on.vel * if on.accent { 1.15 } else { 1.0 }).min(1.25);
        let (kind, amp, level) = match inst {
            Instrument::Kick(p) => (
                Kind::Kick {
                    p: p.clone(),
                    phase: 0.0,
                    click_env: Decay::new(0.006, 0.0),
                },
                Decay::new(p.decay.max(0.05), 0.0),
                0.95,
            ),
            Instrument::Snare(p) => {
                let hz = 1500.0 + p.snap.clamp(0.0, 1.0) * 3000.0;
                (
                    Kind::Snare {
                        p: p.clone(),
                        body: [Osc::default(), Osc::with_phase(0.25)],
                        body_env: Decay::new(0.12, 0.0005),
                        hp: Svf::new(hz * 0.5, 0.1),
                        lp: Svf::new(hz * 3.0, 0.0),
                    },
                    Decay::new(p.decay.max(0.03), 0.0005),
                    0.75,
                )
            }
            Instrument::Clap(p) => (
                Kind::Clap {
                    p: p.clone(),
                    bp: Svf::new(p.tone.clamp(400.0, 5000.0), 0.35),
                },
                Decay::new(p.decay.max(0.05), 0.0),
                1.0,
            ),
            Instrument::Hat(p) => {
                let decay = if p.decay > 0.0 {
                    p.decay
                } else if p.open {
                    0.35
                } else {
                    0.05
                };
                let tone = p.tone.clamp(0.0, 1.0);
                (
                    Kind::Metal {
                        oscs: Default::default(),
                        freq_scale: 1.0 + tone * 0.6,
                        metal: p.metal.clamp(0.0, 1.0),
                        bp: Svf::new(8000.0 + tone * 4000.0, 0.15),
                        hp: Svf::new(6000.0 + tone * 3000.0, 0.05),
                        bell: 0.0,
                        bell_osc: Default::default(),
                    },
                    Decay::new(decay, 0.0003),
                    0.55,
                )
            }
            Instrument::Ride(p) => (
                Kind::Metal {
                    oscs: Default::default(),
                    freq_scale: 1.45 + p.tone * 0.4,
                    metal: 0.75,
                    bp: Svf::new(5500.0 + p.tone * 3000.0, 0.2),
                    hp: Svf::new(3500.0, 0.05),
                    bell: p.bell.clamp(0.0, 1.0),
                    bell_osc: Default::default(),
                },
                Decay::new(p.decay.max(0.2), 0.0005),
                0.45,
            ),
            Instrument::Crash(p) => (
                Kind::Metal {
                    oscs: Default::default(),
                    freq_scale: 1.2 + p.tone * 0.5,
                    metal: 0.35,
                    bp: Svf::new(6000.0 + p.tone * 4000.0, 0.05),
                    hp: Svf::new(3000.0, 0.05),
                    bell: 0.0,
                    bell_osc: Default::default(),
                },
                Decay::new(p.decay.max(0.3), 0.001),
                0.5,
            ),
            Instrument::Tom(p) => (
                Kind::Tom {
                    p: p.clone(),
                    phase: 0.0,
                    lp: Svf::new(2500.0, 0.0),
                },
                Decay::new(p.decay.max(0.05), 0.0005),
                0.85,
            ),
            Instrument::Perc(p) => {
                let pr = (p.pitch / 12.0).exp2();
                let (freq, decay, f) = match p.kind {
                    PercKind::Rim => (1700.0, 0.03, Svf::new(2200.0, 0.4)),
                    PercKind::Cowbell => (587.0, 0.22, Svf::new(900.0, 0.45)),
                    PercKind::Shaker => (0.0, 0.07, Svf::new(7000.0, 0.1)),
                    PercKind::Clave => (2500.0, 0.045, Svf::new(2500.0, 0.2)),
                    PercKind::Conga => (210.0, 0.22, Svf::new(3000.0, 0.0)),
                    PercKind::Snap => (0.0, 0.06, Svf::new(2600.0, 0.3)),
                };
                let attack = if p.kind == PercKind::Shaker {
                    0.012
                } else {
                    0.0004
                };
                (
                    Kind::Perc {
                        kind: p.kind,
                        oscs: Default::default(),
                        freq: freq * pr,
                        f,
                    },
                    Decay::new(decay * p.decay.clamp(0.1, 10.0), attack),
                    0.6,
                )
            }
            Instrument::Synth(_) | Instrument::Sfx(_) => unreachable!("not a drum"),
        };
        Self {
            kind,
            t: 0,
            amp,
            vel,
            ratio,
            noise: Noise::new(on.seed),
            choke: 1.0,
            choking: false,
            level,
        }
    }

    pub fn done(&self) -> bool {
        (self.amp.done() && self.t > 64) || (self.choking && self.choke <= 0.0)
    }

    pub fn is_choking(&self) -> bool {
        self.choking
    }

    pub fn choke(&mut self) {
        self.choking = true;
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        let t = self.t as f32 / SR;
        self.t += 1;
        let a = self.amp.tick();
        let n = self.noise.tick();
        let r = self.ratio;
        let y = match &mut self.kind {
            Kind::Kick {
                p,
                phase,
                click_env,
            } => {
                let penv = (-t / p.pitch_decay.max(0.005)).exp();
                let f = p.tune * r * (p.pitch * penv / 12.0).exp2();
                *phase += f / SR;
                if *phase >= 1.0 {
                    *phase -= 1.0;
                }
                let body = sin2pi(*phase);
                let ce = click_env.tick();
                let click = (n * 0.5 + if t < 0.0008 { 1.0 } else { 0.0 }) * ce * p.click * 0.6;
                saturate(body * a + click, p.drive)
            }
            Kind::Snare {
                p,
                body,
                body_env,
                hp,
                lp,
            } => {
                let be = body_env.tick();
                let f = p.tune * r * (1.0 + 0.5 * (-t / 0.01).exp());
                let b = body[0].next(Wave::Sine, f / SR, 0.5, &mut self.noise) * 0.6
                    + body[1].next(Wave::Sine, f * 1.62 / SR, 0.5, &mut self.noise) * 0.4;
                let nz = lp.lp(hp.hp(n));
                let tone = p.tone.clamp(0.0, 1.0);
                (b * be * tone * 1.4 + nz * a * (1.0 - tone) * 1.2).clamp(-1.5, 1.5)
            }
            Kind::Clap { p, bp } => {
                let claps = p.claps.clamp(1, 6) as f32;
                let gap = p.spread.clamp(0.002, 0.04);
                // Bursts, then the tail (from the main decay envelope, delayed).
                let burst_end = gap * claps;
                let env = if t < burst_end {
                    let k = (t / gap).floor();
                    let local = t - k * gap;
                    (-local / 0.004).exp() * (0.75 + 0.25 * (k / claps))
                } else {
                    let tail_t = t - burst_end;
                    (-tail_t * 6.9 / p.decay.max(0.05)).exp() * 0.8
                };
                let _ = a;
                bp.bp(n) * env
            }
            Kind::Metal {
                oscs,
                freq_scale,
                metal,
                bp,
                hp,
                bell,
                bell_osc,
            } => {
                let mut m = 0.0;
                for (o, &f) in oscs.iter_mut().zip(METAL.iter()) {
                    m += o.square_naive(f * *freq_scale * r / SR);
                }
                let src = m * (1.0 / 6.0) * *metal + n * (1.0 - *metal);
                let mut y = hp.hp(bp.bp(src) * 2.0 + src * 0.3);
                if *bell > 0.0 {
                    let bf = 750.0 * *freq_scale * r;
                    let b = bell_osc[0].next(Wave::Sine, bf / SR, 0.5, &mut self.noise)
                        + 0.6 * bell_osc[1].next(Wave::Sine, bf * 2.76 / SR, 0.5, &mut self.noise);
                    y += b * *bell * 0.25;
                }
                y * a
            }
            Kind::Tom { p, phase, lp } => {
                let f = p.tune * r * (p.pitch * (-t / 0.06).exp() / 12.0).exp2();
                *phase += f / SR;
                if *phase >= 1.0 {
                    *phase -= 1.0;
                }
                let attack_noise = lp.lp(n) * (-t / 0.01).exp() * 0.3;
                sin2pi(*phase) * a + attack_noise
            }
            Kind::Perc {
                kind,
                oscs,
                freq,
                f,
            } => match kind {
                PercKind::Rim => {
                    let tone = oscs[0].next(Wave::Sine, *freq / SR, 0.5, &mut self.noise);
                    (f.bp(n) * 2.0 + tone * 0.6) * a
                }
                PercKind::Cowbell => {
                    let s = oscs[0].next(Wave::Square, *freq / SR, 0.5, &mut self.noise)
                        + oscs[1].next(Wave::Square, *freq * 1.44 / SR, 0.5, &mut self.noise);
                    let fast = 0.6 + 0.4 * (-t / 0.02).exp();
                    f.bp(s) * a * fast * 1.2
                }
                PercKind::Shaker => f.hp(n) * a * 0.8,
                PercKind::Clave => oscs[0].next(Wave::Sine, *freq / SR, 0.5, &mut self.noise) * a,
                PercKind::Conga => {
                    let fr = *freq * (1.0 + 0.3 * (-t / 0.015).exp());
                    let s = oscs[0].next(Wave::Sine, fr / SR, 0.5, &mut self.noise);
                    (s + f.lp(n) * (-t / 0.004).exp() * 0.3) * a
                }
                PercKind::Snap => f.bp(n) * a * 2.5,
            },
        };
        if self.choking {
            self.choke -= 1.0 / (0.004 * SR);
            if self.choke < 0.0 {
                self.choke = 0.0;
            }
        }
        // Clap ignores the main envelope; finish it by time.
        if let Kind::Clap { p, .. } = &self.kind
            && t > p.spread * p.claps as f32 + p.decay * 1.2
        {
            self.choking = true;
            self.choke = 0.0;
        }
        y * self.vel * self.level * self.choke
    }
}
