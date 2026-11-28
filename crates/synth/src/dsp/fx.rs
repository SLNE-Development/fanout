//! Effects: delay, reverb (Freeverb), chorus, bit crusher, note-value parsing.

use super::SR;
use super::filter::OnePole;
use crate::error::{Error, Result};

/// Parse a note value (`1/4`, `3/16`, `1/8d` dotted, `1/8t` triplet) into beats (quarter notes).
pub fn parse_note_value(s: &str) -> Result<f32> {
    let s = s.trim();
    let (body, mult) = if let Some(b) = s.strip_suffix('d') {
        (b, 1.5)
    } else if let Some(b) = s.strip_suffix('t') {
        (b, 2.0 / 3.0)
    } else {
        (s, 1.0)
    };
    let bad = || Error::Invalid(format!("bad note value `{s}` (use 1/8, 3/16, 1/4d, 1/8t)"));
    let (n, d) = body.split_once('/').ok_or_else(bad)?;
    let n: f32 = n.trim().parse().map_err(|_| bad())?;
    let d: f32 = d.trim().parse().map_err(|_| bad())?;
    if n <= 0.0 || d <= 0.0 {
        return Err(bad());
    }
    let beats = n / d * 4.0 * mult;
    if !(0.01..=16.0).contains(&beats) {
        return Err(bad());
    }
    Ok(beats)
}

/// Fractional delay line.
#[derive(Debug, Clone)]
pub struct DelayLine {
    buf: Vec<f32>,
    pos: usize,
}

impl DelayLine {
    pub fn new(max_samples: usize) -> Self {
        Self {
            buf: vec![0.0; max_samples.max(4)],
            pos: 0,
        }
    }

    #[inline]
    pub fn write(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
    }

    /// Read `d` samples behind the last written sample (linear interpolation).
    #[inline]
    pub fn read(&self, d: f32) -> f32 {
        let len = self.buf.len();
        let d = d.clamp(1.0, (len - 2) as f32);
        let i = d.floor();
        let frac = d - i;
        let i = i as usize;
        let a = self.buf[(self.pos + len - i) % len];
        let b = self.buf[(self.pos + len - i - 1) % len];
        a + (b - a) * frac
    }
}

/// Stereo ping-pong delay with damped feedback.
#[derive(Debug, Clone)]
pub struct PingPong {
    l: DelayLine,
    r: DelayLine,
    samples: f32,
    feedback: f32,
    damp_l: OnePole,
    damp_r: OnePole,
    hp_l: OnePole,
    hp_r: OnePole,
}

impl PingPong {
    pub fn new(seconds: f32, feedback: f32) -> Self {
        let samples = (seconds * SR).clamp(16.0, SR * 4.0);
        Self {
            l: DelayLine::new(samples as usize + 8),
            r: DelayLine::new(samples as usize + 8),
            samples,
            feedback: feedback.clamp(0.0, 0.95),
            damp_l: OnePole::new(5000.0),
            damp_r: OnePole::new(5000.0),
            hp_l: OnePole::new(150.0),
            hp_r: OnePole::new(150.0),
        }
    }

    /// Returns the wet signal only.
    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let yl = self.l.read(self.samples);
        let yr = self.r.read(self.samples);
        let input = (l + r) * 0.5;
        let fl = self.hp_l.hp(self.damp_l.lp(yr * self.feedback));
        let fr = self.hp_r.hp(self.damp_r.lp(yl * self.feedback));
        self.l.write(input + fl);
        self.r.write(fr);
        (yl, yr)
    }
}

#[derive(Debug, Clone)]
struct Comb {
    buf: Vec<f32>,
    pos: usize,
    store: f32,
}

impl Comb {
    fn new(n: usize) -> Self {
        Self {
            buf: vec![0.0; n],
            pos: 0,
            store: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf[self.pos];
        self.store = super::flush(out * (1.0 - damp) + self.store * damp);
        self.buf[self.pos] = x + self.store * feedback;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        out
    }
}

#[derive(Debug, Clone)]
struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    fn new(n: usize) -> Self {
        Self {
            buf: vec![0.0; n],
            pos: 0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let b = self.buf[self.pos];
        let out = b - x;
        self.buf[self.pos] = super::flush(x + b * 0.5);
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
        out
    }
}

/// Freeverb-style stereo reverb (8 combs + 4 allpasses per side) with pre-delay and input
/// band-limiting so the tail stays clean.
#[derive(Debug, Clone)]
pub struct Reverb {
    combs: [Vec<Comb>; 2],
    aps: [Vec<Allpass>; 2],
    feedback: f32,
    damp: f32,
    pre: DelayLine,
    pre_samples: f32,
    in_hp: OnePole,
    in_lp: OnePole,
}

const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const APS: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;

impl Reverb {
    /// `size` and `damp` 0..1.
    pub fn new(size: f32, damp: f32) -> Self {
        let scale = SR / 44_100.0;
        let mk_c = |off: usize| {
            COMBS
                .iter()
                .map(|&n| Comb::new(((n + off) as f32 * scale) as usize))
                .collect::<Vec<_>>()
        };
        let mk_a = |off: usize| {
            APS.iter()
                .map(|&n| Allpass::new(((n + off) as f32 * scale) as usize))
                .collect::<Vec<_>>()
        };
        Self {
            combs: [mk_c(0), mk_c(SPREAD)],
            aps: [mk_a(0), mk_a(SPREAD)],
            feedback: 0.7 + size.clamp(0.0, 1.0) * 0.28,
            damp: 0.1 + damp.clamp(0.0, 1.0) * 0.5,
            pre: DelayLine::new((SR * 0.05) as usize),
            pre_samples: SR * 0.02,
            in_hp: OnePole::new(220.0),
            in_lp: OnePole::new(9000.0),
        }
    }

    /// Wet output only.
    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let x = self.in_lp.lp(self.in_hp.hp((l + r) * 0.5));
        self.pre.write(x);
        let x = self.pre.read(self.pre_samples) * 0.03;
        let mut out = [0.0f32; 2];
        for (ch, o) in out.iter_mut().enumerate() {
            let mut acc = 0.0;
            for c in self.combs[ch].iter_mut() {
                acc += c.process(x, self.feedback, self.damp);
            }
            for a in self.aps[ch].iter_mut() {
                acc = a.process(acc);
            }
            *o = acc;
        }
        (out[0], out[1])
    }
}

/// Stereo chorus: two modulated delay lines with opposite LFO phase.
#[derive(Debug, Clone)]
pub struct Chorus {
    l: DelayLine,
    r: DelayLine,
    phase: f32,
    rate: f32,
    depth: f32,
    mix: f32,
}

impl Chorus {
    pub fn new(rate: f32, depth: f32, mix: f32) -> Self {
        Self {
            l: DelayLine::new((SR * 0.05) as usize),
            r: DelayLine::new((SR * 0.05) as usize),
            phase: 0.0,
            rate: rate.clamp(0.05, 8.0),
            depth: depth.clamp(0.0, 1.0),
            mix: mix.clamp(0.0, 1.0),
        }
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.l.write(l);
        self.r.write(r);
        let base = SR * 0.012;
        let span = SR * 0.006 * self.depth;
        let m = super::osc::sin2pi(self.phase);
        let dl = base + span * m;
        let dr = base - span * m;
        self.phase += self.rate / SR;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let wl = self.l.read(dl);
        let wr = self.r.read(dr);
        (
            l * (1.0 - self.mix * 0.5) + wl * self.mix,
            r * (1.0 - self.mix * 0.5) + wr * self.mix,
        )
    }
}

/// Bit depth reduction + sample-and-hold downsampling.
#[derive(Debug, Clone)]
pub struct Crusher {
    levels: f32,
    rate: f32,
    counter: f32,
    hold: (f32, f32),
}

impl Crusher {
    pub fn new(bits: f32, rate: f32) -> Self {
        Self {
            levels: 2f32.powf(bits.clamp(2.0, 16.0) - 1.0),
            rate: rate.clamp(1.0, 32.0),
            counter: 0.0,
            hold: (0.0, 0.0),
        }
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.counter -= 1.0;
        if self.counter <= 0.0 {
            self.counter += self.rate;
            let q = |x: f32| (x * self.levels).round() / self.levels;
            self.hold = (q(l), q(r));
        }
        self.hold
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_values() {
        assert_eq!(parse_note_value("1/4").unwrap(), 1.0);
        assert_eq!(parse_note_value("3/16").unwrap(), 0.75);
        assert_eq!(parse_note_value("1/8d").unwrap(), 0.75);
        assert!((parse_note_value("1/8t").unwrap() - 1.0 / 3.0).abs() < 1e-6);
        assert!(parse_note_value("fast").is_err());
    }
}
