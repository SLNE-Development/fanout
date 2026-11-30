//! Filters: TPT state-variable filter, zero-delay ladder low-pass, biquad, one-pole.

use super::{SR, tanh_fast};

#[inline]
fn prewarp(hz: f32) -> f32 {
    let f = hz.clamp(10.0, SR * 0.45);
    (std::f32::consts::PI * f / SR).tan()
}

/// Topology-preserving-transform state-variable filter (Simper). Stable under fast modulation.
#[derive(Debug, Clone, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    k: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct SvfOut {
    pub lp: f32,
    pub bp: f32,
    pub hp: f32,
}

impl Svf {
    pub fn new(hz: f32, res: f32) -> Self {
        let mut f = Self::default();
        f.set(hz, res);
        f
    }

    /// `res` 0..1 (0 = Q 0.5, 1 ≈ self-oscillation edge).
    pub fn set(&mut self, hz: f32, res: f32) {
        let g = prewarp(hz);
        let q = 0.5 + res.clamp(0.0, 1.0).powf(1.5) * 18.0;
        self.k = 1.0 / q;
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    /// Set with an explicit Q.
    pub fn set_q(&mut self, hz: f32, q: f32) {
        let g = prewarp(hz);
        self.k = 1.0 / q.max(0.1);
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> SvfOut {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = super::flush(2.0 * v1 - self.ic1);
        self.ic2 = super::flush(2.0 * v2 - self.ic2);
        SvfOut {
            lp: v2,
            bp: v1,
            hp: x - self.k * v1 - v2,
        }
    }

    #[inline]
    pub fn lp(&mut self, x: f32) -> f32 {
        self.process(x).lp
    }
    #[inline]
    pub fn hp(&mut self, x: f32) -> f32 {
        self.process(x).hp
    }
    #[inline]
    pub fn bp(&mut self, x: f32) -> f32 {
        self.process(x).bp
    }
}

/// Four-pole zero-delay-feedback ladder low-pass with input saturation (Moog / 303 flavour).
#[derive(Debug, Clone, Default)]
pub struct Ladder {
    s: [f32; 4],
    g: f32,
    k: f32,
}

impl Ladder {
    /// `res` 0..1 (approaches self-oscillation near 1).
    pub fn set(&mut self, hz: f32, res: f32) {
        let g = prewarp(hz);
        self.g = g / (1.0 + g);
        self.k = res.clamp(0.0, 1.0) * 3.85;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let g = self.g;
        let b = 1.0 - g;
        // Sum of state contributions to the last stage output.
        let s = &self.s;
        let sum = g * g * g * b * s[0] + g * g * b * s[1] + g * b * s[2] + b * s[3];
        let g4 = g * g * g * g;
        // Resonance gain compensation keeps the bass when resonance is high.
        let xin = x * (1.0 + 0.6 * self.k);
        let u = tanh_fast((xin - self.k * sum) / (1.0 + self.k * g4));
        let mut inp = u;
        for st in self.s.iter_mut() {
            let v = (inp - *st) * g;
            let y = v + *st;
            *st = super::flush(y + v);
            inp = y;
        }
        inp
    }
}

/// Direct-form-1 biquad with raw coefficients.
#[derive(Debug, Clone)]
pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    pub fn new(b: [f64; 3], a: [f64; 2]) -> Self {
        Self {
            b,
            a,
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// One-pole low-pass (for damping / smoothing).
#[derive(Debug, Clone, Default)]
pub struct OnePole {
    pub z: f32,
    a: f32,
}

impl OnePole {
    pub fn new(hz: f32) -> Self {
        let mut f = Self::default();
        f.set(hz);
        f
    }

    pub fn set(&mut self, hz: f32) {
        self.a = 1.0 - (-std::f32::consts::TAU * hz.clamp(1.0, SR * 0.49) / SR).exp();
    }

    #[inline]
    pub fn lp(&mut self, x: f32) -> f32 {
        self.z += self.a * (x - self.z);
        self.z = super::flush(self.z);
        self.z
    }

    #[inline]
    pub fn hp(&mut self, x: f32) -> f32 {
        x - self.lp(x)
    }
}
