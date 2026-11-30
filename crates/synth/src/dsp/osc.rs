//! Band-limited oscillators (polyBLEP).

use serde::{Deserialize, Serialize};

use crate::rng::Noise;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Wave {
    #[default]
    Saw,
    Square,
    /// Pulse with variable width (`pw`).
    Pulse,
    Triangle,
    Sine,
    Noise,
    /// Two-operator FM (sine carrier + sine modulator), see `fm_ratio` / `fm_index`.
    Fm,
}

#[inline]
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let t = t / dt;
        t + t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

/// Phase-accumulating oscillator. `dt` is frequency / sample rate.
#[derive(Debug, Clone, Default)]
pub struct Osc {
    pub phase: f32,
}

impl Osc {
    pub fn with_phase(phase: f32) -> Self {
        Self {
            phase: phase.rem_euclid(1.0),
        }
    }

    /// Aliasing square (for metallic noise sources where aliasing is harmless).
    #[inline]
    pub fn square_naive(&mut self, dt: f32) -> f32 {
        let y = if self.phase < 0.5 { 1.0 } else { -1.0 };
        self.advance(dt);
        y
    }

    #[inline]
    pub fn advance(&mut self, dt: f32) {
        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= self.phase.floor();
        }
    }

    /// Next sample of a classic waveform (not `Fm`, which is handled by the voice).
    #[inline]
    pub fn next(&mut self, wave: Wave, dt: f32, pw: f32, noise: &mut Noise) -> f32 {
        let dt = dt.clamp(1e-7, 0.49);
        let t = self.phase;
        let y = match wave {
            Wave::Saw => (2.0 * t - 1.0) - poly_blep(t, dt),
            Wave::Square | Wave::Pulse => {
                let w = if wave == Wave::Square {
                    0.5
                } else {
                    pw.clamp(0.05, 0.95)
                };
                let naive = if t < w { 1.0 } else { -1.0 };
                let t2 = (t - w + 1.0).rem_euclid(1.0);
                // Remove the DC offset of asymmetric pulses.
                naive + poly_blep(t, dt) - poly_blep(t2, dt) - (2.0 * w - 1.0)
            }
            Wave::Triangle => 1.0 - 4.0 * (t - 0.5).abs(),
            Wave::Sine | Wave::Fm => sin2pi(t),
            Wave::Noise => noise.tick(),
        };
        self.advance(dt);
        y
    }
}

/// sin(2π·t) for t in [0, 1).
#[inline]
pub fn sin2pi(t: f32) -> f32 {
    let table = sin_table();
    let x = t.rem_euclid(1.0) * SIN_N as f32;
    let i = x as usize;
    let frac = x - i as f32;
    let a = table[i & (SIN_N - 1)];
    let b = table[(i + 1) & (SIN_N - 1)];
    a + (b - a) * frac
}

/// Sine lookup table size (linear interpolation error < 1e-6).
const SIN_N: usize = 4096;

fn sin_table() -> &'static [f32; SIN_N] {
    static TABLE: std::sync::OnceLock<Box<[f32; SIN_N]>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = Box::new([0.0f32; SIN_N]);
        for (i, v) in t.iter_mut().enumerate() {
            *v = (i as f64 / SIN_N as f64 * std::f64::consts::TAU).sin() as f32;
        }
        t
    })
}
