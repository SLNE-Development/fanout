//! Low-level DSP building blocks (all deterministic, no allocation in the sample loop).

pub mod dynamics;
pub mod env;
pub mod filter;
pub mod fx;
pub mod osc;

/// Fixed engine sample rate.
pub const SAMPLE_RATE: u32 = 48_000;
pub const SR: f32 = SAMPLE_RATE as f32;

#[inline]
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[inline]
pub fn gain_to_db(g: f32) -> f32 {
    20.0 * g.max(1e-12).log10()
}

/// Normalised cutoff 0..1 → Hz (20 Hz · 1000^x, so 0.5 ≈ 632 Hz, 1 = 20 kHz).
#[inline]
pub fn cutoff_hz(norm: f32) -> f32 {
    20.0 * 1000f32.powf(norm.clamp(0.0, 1.2))
}

/// Inverse of [`cutoff_hz`].
pub fn hz_to_cutoff(hz: f32) -> f32 {
    (hz.max(20.0) / 20.0).log10() / 3.0
}

/// Cheap, smooth tanh approximation (Padé), accurate to ~1e-3 and bounded to ±1.
#[inline]
pub fn tanh_fast(x: f32) -> f32 {
    let x = x.clamp(-4.5, 4.5);
    let x2 = x * x;
    let y = x * (27.0 + x2) / (27.0 + 9.0 * x2);
    y.clamp(-1.0, 1.0)
}

/// Soft saturation with adjustable drive (0..1), roughly unity gain for small signals.
#[inline]
pub fn saturate(x: f32, drive: f32) -> f32 {
    if drive <= 0.0 {
        return x;
    }
    let k = 1.0 + drive * 8.0;
    // Make-up gain keeps a -6 dBFS signal at about the same level.
    tanh_fast(x * k) * (0.5 / tanh_fast(0.5 * k))
}

/// Equal-power pan law: returns (left, right) gains for pan -1..1.
#[inline]
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let p = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * std::f32::consts::PI;
    (
        p.cos() * std::f32::consts::SQRT_2,
        p.sin() * std::f32::consts::SQRT_2,
    )
}

/// One-pole smoothing coefficient for a time constant in seconds.
#[inline]
pub fn coef(seconds: f32) -> f32 {
    if seconds <= 0.0 {
        0.0
    } else {
        (-1.0 / (seconds * SR)).exp()
    }
}

/// Simple DC blocker.
#[derive(Debug, Clone, Default)]
pub struct DcBlock {
    x1: f32,
    y1: f32,
}

impl DcBlock {
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + 0.9995 * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Flush denormals / tiny values to zero.
#[inline]
pub fn flush(x: f32) -> f32 {
    if x.abs() < 1e-20 { 0.0 } else { x }
}
