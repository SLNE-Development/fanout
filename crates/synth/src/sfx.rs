//! Sound design effects (riser, downlifter, impact, whoosh, sub drop, reverse cymbal) and an API
//! that renders an SFX stem aligned to video cut markers.

use serde::{Deserialize, Serialize};

use crate::dsp::filter::Svf;
use crate::dsp::fx::Reverb;
use crate::dsp::osc::{Osc, Wave, sin2pi};
use crate::dsp::{SAMPLE_RATE, SR, db_to_gain, dynamics, saturate};
use crate::render::Pcm;
use crate::rng::Noise;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SfxKind {
    /// Noise sweep + rising pitch. Ends at the marker.
    Riser,
    /// Falling noise sweep. Starts at the marker.
    Downlifter,
    /// Boom + noise hit. Starts at the marker.
    Impact,
    /// Filtered noise swoosh panning across. Centred on the marker.
    Whoosh,
    /// Sine sub falling in pitch. Starts at the marker.
    SubDrop,
    /// Cymbal swelling up. Ends at the marker.
    ReverseCymbal,
}

impl SfxKind {
    pub const ALL: [SfxKind; 6] = [
        SfxKind::Riser,
        SfxKind::Downlifter,
        SfxKind::Impact,
        SfxKind::Whoosh,
        SfxKind::SubDrop,
        SfxKind::ReverseCymbal,
    ];

    pub fn default_length_ms(self) -> f64 {
        match self {
            SfxKind::Riser => 4000.0,
            SfxKind::Downlifter => 2500.0,
            SfxKind::Impact => 2500.0,
            SfxKind::Whoosh => 900.0,
            SfxKind::SubDrop => 1800.0,
            SfxKind::ReverseCymbal => 2000.0,
        }
    }

    /// Where the effect sits relative to its marker: 1 = ends at the marker, 0.5 = centred,
    /// 0 = starts at the marker.
    pub fn anchor(self) -> f64 {
        match self {
            SfxKind::Riser | SfxKind::ReverseCymbal => 1.0,
            SfxKind::Whoosh => 0.5,
            _ => 0.0,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SfxKind::Riser => "riser",
            SfxKind::Downlifter => "downlifter",
            SfxKind::Impact => "impact",
            SfxKind::Whoosh => "whoosh",
            SfxKind::SubDrop => "sub_drop",
            SfxKind::ReverseCymbal => "reverse_cymbal",
        }
    }
}

/// A placed sound effect (e.g. at a video cut).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SfxMarker {
    /// Marker time in milliseconds (the cut).
    pub at_ms: f64,
    pub kind: SfxKind,
    /// Effect length in ms (default per kind).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_ms: Option<f64>,
    /// Gain in dB.
    #[serde(default)]
    pub gain_db: f32,
}

#[derive(Debug, Clone)]
pub struct SfxVoice {
    kind: SfxKind,
    len: usize,
    t: usize,
    vel: f32,
    nl: Noise,
    nr: Noise,
    fl: Svf,
    fr: Svf,
    hp: [Svf; 2],
    oscs: [Osc; 6],
    phase: f32,
    choke: f32,
    choking: bool,
}

const METAL: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];

impl SfxVoice {
    pub fn new(kind: SfxKind, len: usize, vel: f32, seed: u64) -> Self {
        Self {
            kind,
            len: len.max(64),
            t: 0,
            vel,
            nl: Noise::new(seed),
            nr: Noise::new(seed ^ 0x5555),
            fl: Svf::default(),
            fr: Svf::default(),
            hp: [Svf::new(3000.0, 0.0), Svf::new(3000.0, 0.0)],
            oscs: [
                Osc::default(),
                Osc::with_phase(0.31),
                Osc::with_phase(0.57),
                Osc::with_phase(0.13),
                Osc::with_phase(0.77),
                Osc::with_phase(0.41),
            ],
            phase: 0.0,
            choke: 1.0,
            choking: false,
        }
    }

    pub fn done(&self) -> bool {
        self.t >= self.len || (self.choking && self.choke <= 0.0)
    }

    pub fn is_choking(&self) -> bool {
        self.choking
    }

    pub fn choke(&mut self) {
        self.choking = true;
    }

    #[inline]
    pub fn tick(&mut self) -> (f32, f32) {
        if self.t >= self.len {
            return (0.0, 0.0);
        }
        let x = self.t as f32 / self.len as f32; // 0..1 progress
        let secs = self.t as f32 / SR;
        let len_s = self.len as f32 / SR;
        let update = self.t.is_multiple_of(16);
        self.t += 1;
        let nl = self.nl.tick();
        let nr = self.nr.tick();
        // Edge fades against clicks.
        let fade_in = (secs / 0.004).min(1.0);
        let fade_out = ((len_s - secs) / 0.006).clamp(0.0, 1.0);
        let (l, r) = match self.kind {
            SfxKind::Riser => {
                if update {
                    let hz = 250.0 * (40.0f32).powf(x * x);
                    self.fl.set(hz, 0.55);
                    self.fr.set(hz * 1.05, 0.55);
                }
                let amp = x.powf(1.6);
                let f = 150.0 * (8.0f32).powf(x * x);
                let mut tone = 0.0;
                for (i, o) in self.oscs.iter_mut().take(3).enumerate() {
                    let det = [1.0, 1.007, 0.993][i];
                    tone += o.next(Wave::Saw, f * det / SR, 0.5, &mut self.nl);
                }
                let tone = self.hp[0].lp(tone * 0.12);
                let tl = self.fl.bp(nl * 1.2) + tone;
                let tr = self.fr.bp(nr * 1.2) + tone;
                (tl * amp * 0.35, tr * amp * 0.35)
            }
            SfxKind::Downlifter => {
                if update {
                    let hz = 9000.0 * (1.0 / 45.0f32).powf(x.sqrt());
                    self.fl.set(hz, 0.4);
                    self.fr.set(hz * 0.95, 0.4);
                }
                let amp = (1.0 - x).powf(1.5);
                (self.fl.bp(nl) * amp * 1.3, self.fr.bp(nr) * amp * 1.3)
            }
            SfxKind::Impact => {
                let f = 40.0 + 110.0 * (-secs / 0.08).exp();
                self.phase += f / SR;
                if self.phase >= 1.0 {
                    self.phase -= 1.0;
                }
                let boom = sin2pi(self.phase) * (-secs * 4.6 / len_s.max(0.2)).exp();
                if update {
                    let hz = 200.0 + 4000.0 * (-secs / 0.15).exp();
                    self.fl.set(hz, 0.1);
                    self.fr.set(hz, 0.1);
                }
                let ne = (-secs / (0.12 + len_s * 0.1)).exp();
                let b = saturate(boom * 0.9, 0.4);
                (b + self.fl.lp(nl) * ne * 0.6, b + self.fr.lp(nr) * ne * 0.6)
            }
            SfxKind::Whoosh => {
                let bell = (std::f32::consts::PI * x).sin().powi(2);
                if update {
                    let hz = 400.0 + 5000.0 * bell;
                    self.fl.set(hz, 0.45);
                    self.fr.set(hz, 0.45);
                }
                let pan = x * 2.0 - 1.0;
                let (gl, gr) = crate::dsp::pan_gains(pan * 0.8);
                let n = (nl + nr) * 0.5;
                let s = self.fl.bp(n) * bell * 1.6;
                let s2 = self.fr.bp(nr) * bell * 0.4;
                (s * gl + s2, s * gr + s2)
            }
            SfxKind::SubDrop => {
                let f = 30.0 + 70.0 * (-secs * 3.0 / len_s.max(0.1)).exp();
                self.phase += f / SR;
                if self.phase >= 1.0 {
                    self.phase -= 1.0;
                }
                let amp = (1.0 - x).powf(1.2);
                let s = saturate(sin2pi(self.phase) * amp, 0.3);
                (s, s)
            }
            SfxKind::ReverseCymbal => {
                let mut m = 0.0;
                for (o, &f) in self.oscs.iter_mut().zip(METAL.iter()) {
                    m += o.next(Wave::Square, f * 1.4 / SR, 0.5, &mut self.nl);
                }
                let amp = (-(1.0 - x) * 5.0).exp() * x.min(1.0);
                let sl = self.hp[0].hp(m * 0.12 + nl * 0.6);
                let sr = self.hp[1].hp(m * 0.12 + nr * 0.6);
                (sl * amp, sr * amp)
            }
        };
        if self.choking {
            self.choke = (self.choke - 1.0 / (0.004 * SR)).max(0.0);
        }
        let g = fade_in * fade_out * self.vel * self.choke * 0.7;
        (l * g, r * g)
    }
}

/// Render SFX placed at marker times into one stereo stem.
///
/// `duration_ms`: total stem length (`None` = until the last effect ends). Effects are aligned as
/// described by [`SfxKind::anchor`]; parts before 0 ms are cut. The stem is peak limited to -1 dBFS
/// and is deterministic for a given `seed`.
pub fn render_sfx(markers: &[SfxMarker], duration_ms: Option<f64>, seed: u64) -> Pcm {
    let mut placed: Vec<(i64, usize, &SfxMarker)> = markers
        .iter()
        .map(|m| {
            let len_ms = m
                .length_ms
                .unwrap_or_else(|| m.kind.default_length_ms())
                .clamp(50.0, 30_000.0);
            let start_ms = m.at_ms - len_ms * m.kind.anchor();
            let start = (start_ms * SR as f64 / 1000.0).round() as i64;
            let len = (len_ms * SR as f64 / 1000.0).round() as usize;
            (start, len, m)
        })
        .collect();
    placed.sort_by_key(|p| p.0);
    let end = placed
        .iter()
        .map(|(s, l, _)| s + *l as i64)
        .max()
        .unwrap_or(0)
        .max(0) as usize;
    let frames = match duration_ms {
        Some(d) => (d.max(0.0) * SR as f64 / 1000.0).round() as usize,
        None => end + (SR * 0.5) as usize,
    };
    let mut buf = vec![0.0f32; frames * 2];
    let mut verb = Reverb::new(0.6, 0.5);
    for (i, (start, len, m)) in placed.iter().enumerate() {
        let mut v = SfxVoice::new(m.kind, *len, 1.0, crate::rng::hash(seed, &[i as u64]));
        let g = db_to_gain(m.gain_db);
        for k in 0..*len {
            let (l, r) = v.tick();
            let pos = start + k as i64;
            if pos < 0 {
                continue;
            }
            let pos = pos as usize;
            if pos >= frames {
                break;
            }
            buf[2 * pos] += l * g;
            buf[2 * pos + 1] += r * g;
        }
    }
    // A touch of shared reverb glues the effects to the music.
    for i in 0..frames {
        let (wl, wr) = verb.process(buf[2 * i], buf[2 * i + 1]);
        buf[2 * i] += wl * 0.25;
        buf[2 * i + 1] += wr * 0.25;
    }
    dynamics::limit(&mut buf, db_to_gain(-1.0));
    Pcm {
        sample_rate: SAMPLE_RATE,
        samples: buf,
    }
}
