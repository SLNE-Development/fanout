//! Dynamics: compressor, offline look-ahead limiter, loudness measurement (BS.1770-style).

use super::filter::Biquad;
use super::{SR, coef, db_to_gain, gain_to_db};

/// Feed-forward stereo-linked compressor with soft knee.
#[derive(Debug, Clone)]
pub struct Compressor {
    threshold: f32,
    ratio: f32,
    att: f32,
    rel: f32,
    env_db: f32,
    makeup: f32,
    peak: f32,
    count: u32,
    gain: f32,
    target: f32,
}

/// The gain computer runs every `CTRL` samples (peak over that window); the applied gain is
/// smoothed per sample.
const CTRL: u32 = 8;

impl Compressor {
    pub fn new(threshold_db: f32, ratio: f32, attack: f32, release: f32, makeup_db: f32) -> Self {
        let makeup = db_to_gain(makeup_db);
        Self {
            threshold: threshold_db,
            ratio: ratio.max(1.0),
            att: coef(attack).powi(CTRL as i32),
            rel: coef(release).powi(CTRL as i32),
            env_db: 0.0,
            makeup,
            peak: 0.0,
            count: 0,
            gain: makeup,
            target: makeup,
        }
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        self.peak = self.peak.max(l.abs().max(r.abs()));
        self.count += 1;
        if self.count >= CTRL {
            let over = gain_to_db(self.peak) - self.threshold;
            let knee = 6.0;
            let gr = if over <= -knee / 2.0 {
                0.0
            } else if over >= knee / 2.0 {
                over * (1.0 - 1.0 / self.ratio)
            } else {
                let x = over + knee / 2.0;
                (1.0 - 1.0 / self.ratio) * x * x / (2.0 * knee)
            };
            let c = if gr > self.env_db { self.att } else { self.rel };
            self.env_db = gr + (self.env_db - gr) * c;
            self.target = db_to_gain(-self.env_db) * self.makeup;
            self.peak = 0.0;
            self.count = 0;
        }
        self.gain += (self.target - self.gain) * (1.0 / CTRL as f32);
        (l * self.gain, r * self.gain)
    }
}

/// Offline brick-wall limiter on an interleaved stereo buffer. Look-ahead 5 ms, release 80 ms.
/// Guarantees |sample| <= ceiling (linear).
pub fn limit(buf: &mut [f32], ceiling: f32) {
    let frames = buf.len() / 2;
    if frames == 0 {
        return;
    }
    let look = (SR * 0.005) as usize;
    // Required gain per frame.
    let req: Vec<f32> = (0..frames)
        .map(|i| {
            let p = buf[2 * i].abs().max(buf[2 * i + 1].abs());
            if p > ceiling { ceiling / p } else { 1.0 }
        })
        .collect();
    // Forward-looking window minimum: w[i] = min(req[i..i+look]).
    let mut w = vec![1.0f32; frames];
    let mut dq: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    for j in (0..frames).rev() {
        while let Some(&b) = dq.back() {
            if req[b] >= req[j] {
                dq.pop_back();
            } else {
                break;
            }
        }
        dq.push_back(j);
        while let Some(&f) = dq.front() {
            if f >= j + look {
                dq.pop_front();
            } else {
                break;
            }
        }
        w[j] = req[*dq.front().expect("non-empty")];
    }
    // Moving average over the previous `look` frames: stays <= req at every peak.
    let mut sum = 0.0f64;
    let mut smooth = vec![1.0f32; frames];
    for i in 0..frames {
        sum += w[i] as f64;
        if i >= look {
            sum -= w[i - look] as f64;
        }
        let n = look.min(i + 1);
        // Pad the start with gain 1 (as if the signal was silent before).
        let padded = sum + (look - n) as f64;
        smooth[i] = (padded / look as f64) as f32;
    }
    // Release smoothing (gain only recovers slowly).
    let rel = coef(0.08);
    let mut g = 1.0f32;
    for i in 0..frames {
        let target = smooth[i];
        g = if target < g {
            target
        } else {
            target + (g - target) * rel
        };
        let l = buf[2 * i] * g;
        let r = buf[2 * i + 1] * g;
        buf[2 * i] = l.clamp(-ceiling, ceiling);
        buf[2 * i + 1] = r.clamp(-ceiling, ceiling);
    }
}

/// Integrated loudness in LUFS of an interleaved 48 kHz stereo buffer (K-weighting, 400 ms blocks,
/// absolute gate -70 LUFS, relative gate -10 LU). Returns -70 for silence.
pub fn loudness_lufs(buf: &[f32]) -> f32 {
    let frames = buf.len() / 2;
    let mk = || {
        (
            Biquad::new(
                [
                    1.535_124_859_586_97,
                    -2.691_696_189_406_38,
                    1.198_392_810_852_85,
                ],
                [-1.690_659_293_182_41, 0.732_480_774_215_85],
            ),
            Biquad::new(
                [1.0, -2.0, 1.0],
                [-1.990_047_454_833_98, 0.990_072_250_366_21],
            ),
        )
    };
    let (mut a1, mut a2) = mk();
    let (mut b1, mut b2) = mk();
    let hop = (SR * 0.1) as usize;
    let mut hops: Vec<f64> = Vec::with_capacity(frames / hop + 1);
    let mut acc = 0.0f64;
    let mut n = 0;
    for i in 0..frames {
        let l = a2.process(a1.process(buf[2 * i] as f64));
        let r = b2.process(b1.process(buf[2 * i + 1] as f64));
        acc += l * l + r * r;
        n += 1;
        if n == hop {
            hops.push(acc / hop as f64);
            acc = 0.0;
            n = 0;
        }
    }
    if hops.len() < 4 {
        if n > 0 {
            hops.push(acc / n as f64);
        }
        let ms = hops.iter().sum::<f64>() / hops.len().max(1) as f64;
        return if ms <= 0.0 {
            -70.0
        } else {
            (-0.691 + 10.0 * ms.log10()) as f32
        };
    }
    let blocks: Vec<f64> = hops
        .windows(4)
        .map(|w| w.iter().sum::<f64>() / 4.0)
        .collect();
    let to_lufs = |ms: f64| -0.691 + 10.0 * ms.max(1e-20).log10();
    let abs: Vec<f64> = blocks
        .iter()
        .copied()
        .filter(|&m| to_lufs(m) > -70.0)
        .collect();
    if abs.is_empty() {
        return -70.0;
    }
    let mean = abs.iter().sum::<f64>() / abs.len() as f64;
    let rel_gate = to_lufs(mean) - 10.0;
    let gated: Vec<f64> = abs.into_iter().filter(|&m| to_lufs(m) > rel_gate).collect();
    let mean = gated.iter().sum::<f64>() / gated.len().max(1) as f64;
    to_lufs(mean) as f32
}

/// Peak absolute sample value.
pub fn peak(buf: &[f32]) -> f32 {
    buf.iter().fold(0.0f32, |m, &x| m.max(x.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_respects_ceiling() {
        let mut buf: Vec<f32> = (0..48_000)
            .flat_map(|i| {
                let x = (i as f32 * 0.05).sin() * if i % 5000 < 100 { 3.0 } else { 0.5 };
                [x, -x]
            })
            .collect();
        limit(&mut buf, 0.9);
        assert!(peak(&buf) <= 0.9 + 1e-6);
    }

    #[test]
    fn loudness_of_sine() {
        // A 1 kHz sine at -20 dBFS on both channels reads about -20 LUFS + 3 dB (two channels).
        let a = db_to_gain(-20.0);
        let buf: Vec<f32> = (0..48_000 * 3)
            .flat_map(|i| {
                let x = a * (std::f32::consts::TAU * 1000.0 * i as f32 / SR).sin();
                [x, x]
            })
            .collect();
        let l = loudness_lufs(&buf);
        assert!((l - (-20.0)).abs() < 0.6, "{l}");
    }
}
