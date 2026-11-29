//! Onset detection, tempo estimation and beat tracking on mono PCM.
//!
//! - Onset strength: spectral flux of the log-compressed STFT magnitude (Hann window), high-passed
//!   with a moving average and half-wave rectified.
//! - Onsets: adaptive-threshold peak picking on the onset strength.
//! - Tempo: autocorrelation of the onset strength, weighted by a log-Gaussian tempo prior around
//!   120 BPM, refined by parabolic interpolation.
//! - Beats: dynamic-programming beat tracker (Ellis 2007).
//! - Downbeats: assumes 4/4 and picks the bar phase with the strongest onsets.

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex};
use serde::{Deserialize, Serialize};

use super::pcm::Pcm;

const N_FFT: usize = 1024;
const HOP: usize = 256;
const MIN_BPM: f64 = 50.0;
const MAX_BPM: f64 = 220.0;
const PRIOR_BPM: f64 = 120.0;
const PRIOR_OCTAVES: f64 = 1.0;
const TIGHTNESS: f64 = 100.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OnsetEnvelope {
    /// Frames per second of `strength`.
    pub frame_rate: f64,
    /// Onset strength per frame, normalised to unit standard deviation.
    pub strength: Vec<f32>,
}

impl OnsetEnvelope {
    pub fn frame_to_ms(&self, frame: usize) -> u64 {
        (frame as f64 * 1000.0 / self.frame_rate).round() as u64
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeatAnalysis {
    /// Estimated tempo; 0 when there is no rhythmic content.
    pub bpm: f64,
    /// 0 (no clear pulse) … 1 (metronome-like).
    pub confidence: f64,
    pub beats_ms: Vec<u64>,
    /// Every 4th beat, phase chosen by onset strength (assumes 4/4).
    pub downbeats_ms: Vec<u64>,
    pub onsets_ms: Vec<u64>,
}

/// Spectral-flux onset strength.
pub fn onset_envelope(pcm: &Pcm) -> OnsetEnvelope {
    let frame_rate = pcm.sample_rate as f64 / HOP as f64;
    if pcm.samples.len() < N_FFT {
        return OnsetEnvelope {
            frame_rate,
            strength: Vec::new(),
        };
    }
    let window: Vec<f32> = (0..N_FFT)
        .map(|i| {
            let x = std::f32::consts::PI * 2.0 * i as f32 / N_FFT as f32;
            0.5 - 0.5 * x.cos()
        })
        .collect();
    let fft: Arc<dyn Fft<f32>> = FftPlanner::new().plan_fft_forward(N_FFT);
    let bins = N_FFT / 2 + 1;
    // Centre frames: frame t is centred on sample t * HOP.
    let pad = N_FFT / 2;
    let total = pcm.samples.len();
    let frames = total / HOP + 1;
    let sample = |i: isize| -> f32 {
        if i < 0 || i as usize >= total {
            0.0
        } else {
            pcm.samples[i as usize]
        }
    };
    // Frequency weighting ~1/f: kicks and bass carry the beat; without it the many hi-hat bins dominate the
    // flux and the tracker locks onto 16th or off-beat hats (house, trap renders were a 16th/half beat off).
    let weight: Vec<f32> = (0..bins)
        .map(|k| if k == 0 { 0.0 } else { 4.0 / (k as f32 + 3.0) })
        .collect();
    let mut prev = vec![0f32; bins];
    let mut cur = vec![0f32; bins];
    let mut buf = vec![Complex::new(0f32, 0f32); N_FFT];
    let mut flux = Vec::with_capacity(frames);
    for t in 0..frames {
        let start = (t * HOP) as isize - pad as isize;
        for (i, b) in buf.iter_mut().enumerate() {
            *b = Complex::new(sample(start + i as isize) * window[i], 0.0);
        }
        fft.process(&mut buf);
        for k in 0..bins {
            cur[k] = (1.0 + 100.0 * buf[k].norm()).ln();
        }
        let f = if t == 0 {
            0.0
        } else {
            cur.iter()
                .zip(&prev)
                .zip(&weight)
                .map(|((c, p), w)| w * (c - p).max(0.0))
                .sum::<f32>()
        };
        flux.push(f);
        std::mem::swap(&mut prev, &mut cur);
    }
    // High-pass: subtract a ~0.25 s moving average, rectify.
    let half = ((frame_rate * 0.125) as usize).max(1);
    let avg = moving_average(&flux, half);
    let mut strength: Vec<f32> = flux
        .iter()
        .zip(&avg)
        .map(|(f, a)| (f - a).max(0.0))
        .collect();
    let mean = strength.iter().sum::<f32>() / strength.len().max(1) as f32;
    let var =
        strength.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / strength.len().max(1) as f32;
    let std = var.sqrt();
    if std > 1e-9 {
        for v in &mut strength {
            *v /= std;
        }
    }
    OnsetEnvelope {
        frame_rate,
        strength,
    }
}

fn moving_average(x: &[f32], half: usize) -> Vec<f32> {
    let mut prefix = vec![0f64; x.len() + 1];
    for (i, v) in x.iter().enumerate() {
        prefix[i + 1] = prefix[i] + *v as f64;
    }
    (0..x.len())
        .map(|i| {
            let a = i.saturating_sub(half);
            let b = (i + half + 1).min(x.len());
            ((prefix[b] - prefix[a]) / (b - a) as f64) as f32
        })
        .collect()
}

fn gaussian_smooth(x: &[f32], sigma: f64) -> Vec<f32> {
    let radius = (sigma * 3.0).ceil() as isize;
    let kernel: Vec<f64> = (-radius..=radius)
        .map(|i| (-0.5 * (i as f64 / sigma).powi(2)).exp())
        .collect();
    let norm: f64 = kernel.iter().sum();
    (0..x.len() as isize)
        .map(|t| {
            let mut acc = 0f64;
            for (k, w) in kernel.iter().enumerate() {
                let idx = t + k as isize - radius;
                if idx >= 0 && (idx as usize) < x.len() {
                    acc += w * x[idx as usize] as f64;
                }
            }
            (acc / norm) as f32
        })
        .collect()
}

/// Peak picking: local maximum within ±50 ms, above the local mean (±0.5 s) plus `delta`,
/// at least 60 ms apart.
pub fn pick_onsets(env: &OnsetEnvelope, delta: f32) -> Vec<usize> {
    let s = &env.strength;
    let w = ((env.frame_rate * 0.05) as usize).max(1);
    let mean = moving_average(s, (env.frame_rate * 0.5) as usize);
    let min_gap = ((env.frame_rate * 0.06) as usize).max(1);
    let mut out: Vec<usize> = Vec::new();
    for i in 0..s.len() {
        let a = i.saturating_sub(w);
        let b = (i + w + 1).min(s.len());
        let is_max = s[a..b].iter().all(|v| *v <= s[i]);
        if is_max && s[i] > mean[i] + delta && s[i] > 0.0 {
            if let Some(&last) = out.last()
                && i - last < min_gap
            {
                continue;
            }
            out.push(i);
        }
    }
    out
}

/// Tempo in BPM from the onset envelope plus a confidence in `0..=1`.
pub fn estimate_tempo(env: &OnsetEnvelope) -> (f64, f64) {
    let s = &env.strength;
    let fr = env.frame_rate;
    let min_lag = (fr * 60.0 / MAX_BPM).floor().max(1.0) as usize;
    let max_lag = ((fr * 60.0 / MIN_BPM).ceil() as usize).min(s.len().saturating_sub(1));
    if s.len() < 4 || max_lag <= min_lag + 1 {
        return (0.0, 0.0);
    }
    // Light smoothing so onsets that fall between frames still line up at integer lags.
    let s = &gaussian_smooth(s, 1.5);
    let mean = s.iter().sum::<f32>() / s.len() as f32;
    let centred: Vec<f32> = s.iter().map(|v| v - mean).collect();
    let ac = |lag: usize| -> f64 {
        let n = centred.len() - lag;
        centred[..n]
            .iter()
            .zip(&centred[lag..])
            .map(|(a, b)| (*a as f64) * (*b as f64))
            .sum::<f64>()
            / n as f64
    };
    let ac0 = ac(0);
    if ac0 <= 1e-12 {
        return (0.0, 0.0);
    }
    let raw: Vec<f64> = (0..=max_lag + 1)
        .map(|l| {
            if l >= min_lag.saturating_sub(1) {
                ac(l)
            } else {
                0.0
            }
        })
        .collect();
    let mut best = min_lag;
    let mut best_score = f64::MIN;
    for (lag, value) in raw.iter().enumerate().take(max_lag + 1).skip(min_lag) {
        let bpm = 60.0 * fr / lag as f64;
        let prior = (-0.5 * ((bpm / PRIOR_BPM).log2() / PRIOR_OCTAVES).powi(2)).exp();
        // Harmonic support: a true beat period also correlates at twice the lag.
        let double = if 2 * lag < centred.len() {
            ac(2 * lag).max(0.0)
        } else {
            0.0
        };
        let score = (value + 0.5 * double) * prior;
        if score > best_score {
            best_score = score;
            best = lag;
        }
    }
    // Parabolic refinement around the peak.
    let (y0, y1, y2) = (raw[best - 1], raw[best], raw[best + 1]);
    let denom = y0 - 2.0 * y1 + y2;
    let shift = if denom.abs() > 1e-12 {
        (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    let lag = best as f64 + shift;
    let bpm = 60.0 * fr / lag;
    // Confidence: normalised autocorrelation at the beat lag compared with its neighbourhood.
    let norm_peak = (y1 / ac0).clamp(0.0, 1.0);
    let lo = (best / 2).max(1);
    let hi = (best + best / 2).min(raw.len() - 1);
    let around = raw[lo..=hi].iter().sum::<f64>() / (hi - lo + 1) as f64;
    let contrast = if y1 > 0.0 {
        ((y1 - around.max(0.0)) / y1).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (bpm, (norm_peak * contrast).clamp(0.0, 1.0))
}

/// Dynamic-programming beat tracker; returns beat frames.
pub fn track_beats(env: &OnsetEnvelope, bpm: f64) -> Vec<usize> {
    let s = &env.strength;
    if bpm <= 0.0 || s.is_empty() {
        return Vec::new();
    }
    let period = 60.0 * env.frame_rate / bpm;
    // Smooth the local score with a Gaussian ~ period/32 wide.
    let sigma = (period / 32.0).max(1.0);
    let radius = (sigma * 3.0) as isize;
    let kernel: Vec<f64> = (-radius..=radius)
        .map(|i| (-0.5 * (i as f64 / sigma).powi(2)).exp())
        .collect();
    let local: Vec<f64> = (0..s.len() as isize)
        .map(|t| {
            kernel
                .iter()
                .enumerate()
                .map(|(k, w)| {
                    let idx = t + k as isize - radius;
                    if idx >= 0 && (idx as usize) < s.len() {
                        w * s[idx as usize] as f64
                    } else {
                        0.0
                    }
                })
                .sum()
        })
        .collect();
    let n = local.len();
    let mut score = vec![0f64; n];
    let mut back = vec![usize::MAX; n];
    let lo = (period / 2.0).round() as usize;
    let hi = (period * 2.0).round() as usize;
    for t in 0..n {
        let mut best = 0f64;
        let mut arg = usize::MAX;
        if t >= lo.max(1) {
            let from = t.saturating_sub(hi);
            for (tau, prev) in score.iter().enumerate().take(t - lo.max(1) + 1).skip(from) {
                let gap = (t - tau) as f64;
                let penalty = TIGHTNESS * (gap / period).ln().powi(2);
                let v = prev - penalty;
                if arg == usize::MAX || v > best {
                    best = v;
                    arg = tau;
                }
            }
        }
        if arg != usize::MAX && best > 0.0 {
            score[t] = local[t] + best;
            back[t] = arg;
        } else {
            score[t] = local[t];
        }
    }
    // End on the best-scoring frame within the last period that is a local-score peak.
    let tail_start = n.saturating_sub(period.ceil() as usize + 1);
    let mut end = (tail_start..n)
        .max_by(|a, b| score[*a].total_cmp(&score[*b]))
        .unwrap_or(n - 1);
    let mut beats = vec![end];
    while back[end] != usize::MAX {
        end = back[end];
        beats.push(end);
    }
    beats.reverse();
    // Drop leading beats before the first real onset energy.
    let thresh = 0.1 * local.iter().cloned().fold(0.0, f64::max);
    while beats.len() > 1 && local[beats[0]] < thresh {
        beats.remove(0);
    }
    beats
}

/// Picks the bar phase (0–3) whose beats carry the most onset strength.
fn downbeat_phase(env: &OnsetEnvelope, beats: &[usize]) -> usize {
    (0..4.min(beats.len().max(1)))
        .max_by(|a, b| {
            let sum = |p: usize| -> f64 {
                let v: Vec<f64> = beats
                    .iter()
                    .skip(p)
                    .step_by(4)
                    .map(|f| env.strength.get(*f).copied().unwrap_or(0.0) as f64)
                    .collect();
                v.iter().sum::<f64>() / v.len().max(1) as f64
            };
            sum(*a).total_cmp(&sum(*b))
        })
        .unwrap_or(0)
}

/// Full beat analysis of a PCM buffer.
pub fn analyze_beats(pcm: &Pcm) -> BeatAnalysis {
    let env = onset_envelope(pcm);
    let onsets = pick_onsets(&env, 0.5);
    let (bpm, confidence) = estimate_tempo(&env);
    if confidence < 0.05 || bpm <= 0.0 {
        return BeatAnalysis {
            bpm: 0.0,
            confidence,
            beats_ms: Vec::new(),
            downbeats_ms: Vec::new(),
            onsets_ms: onsets.iter().map(|f| env.frame_to_ms(*f)).collect(),
        };
    }
    let beats = track_beats(&env, bpm);
    let phase = downbeat_phase(&env, &beats);
    BeatAnalysis {
        bpm: (bpm * 10.0).round() / 10.0,
        confidence,
        beats_ms: beats.iter().map(|f| env.frame_to_ms(*f)).collect(),
        downbeats_ms: beats
            .iter()
            .skip(phase)
            .step_by(4)
            .map(|f| env.frame_to_ms(*f))
            .collect(),
        onsets_ms: onsets.iter().map(|f| env.frame_to_ms(*f)).collect(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Click track: short decaying 1.5 kHz bursts; every 4th click (the downbeat) is louder.
    pub(crate) fn click_track(sr: u32, bpm: f64, seconds: f64, offset_s: f64) -> Pcm {
        let n = (sr as f64 * seconds) as usize;
        let mut samples = vec![0f32; n];
        // A little noise floor so silence is not perfectly zero.
        let mut seed = 12345u32;
        for s in samples.iter_mut() {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *s = ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.002;
        }
        let period = 60.0 / bpm;
        let mut k = 0usize;
        loop {
            let t0 = offset_s + k as f64 * period;
            if t0 >= seconds {
                break;
            }
            let amp = if k.is_multiple_of(4) { 0.9 } else { 0.45 };
            let start = (t0 * sr as f64) as usize;
            for i in 0..(sr as usize / 50) {
                if start + i >= n {
                    break;
                }
                let t = i as f64 / sr as f64;
                samples[start + i] +=
                    (amp * (-t * 200.0).exp() * (2.0 * std::f64::consts::PI * 1500.0 * t).sin())
                        as f32;
            }
            k += 1;
        }
        Pcm {
            sample_rate: sr,
            samples,
        }
    }

    fn check_grid(bpm: f64, offset: f64) {
        let pcm = click_track(22_050, bpm, 20.0, offset);
        let a = analyze_beats(&pcm);
        assert!((a.bpm - bpm).abs() < 1.0, "bpm {} vs {bpm}", a.bpm);
        assert!(a.confidence > 0.3, "confidence {}", a.confidence);
        let period_ms = 60_000.0 / bpm;
        // Every tracked beat lies within 25 ms of the click grid.
        for b in &a.beats_ms {
            let rel = (*b as f64 - offset * 1000.0) / period_ms;
            let err = (rel - rel.round()).abs() * period_ms;
            assert!(err < 25.0, "beat {b} off grid by {err} ms");
        }
        let expected = ((20.0 - offset) * 1000.0 / period_ms) as usize;
        assert!(
            a.beats_ms.len() + 3 >= expected,
            "{} beats, expected ~{expected}",
            a.beats_ms.len()
        );
        // Downbeats land on the accented clicks (k % 4 == 0).
        for d in &a.downbeats_ms {
            let k = ((*d as f64 - offset * 1000.0) / period_ms).round() as i64;
            assert_eq!(k % 4, 0, "downbeat {d} is click {k}");
        }
        assert!(a.onsets_ms.len() + 3 >= expected);
    }

    #[test]
    fn click_track_120() {
        check_grid(120.0, 0.25);
    }

    #[test]
    fn click_track_95() {
        check_grid(95.0, 0.1);
    }

    #[test]
    fn click_track_72() {
        check_grid(72.0, 0.3);
    }

    #[test]
    fn click_track_150() {
        check_grid(150.0, 0.5);
    }

    /// House-like loop: a 55 Hz kick thump on every beat under loud 16th-note noise hats with an accented
    /// open hat on the off-beat 8ths. Beats must land on the kicks, not on the off-beat hats.
    #[test]
    fn kick_under_sixteenth_hats_sets_the_phase() {
        let sr = 22_050u32;
        let bpm = 128.0;
        let seconds = 20.0;
        let n = (sr as f64 * seconds) as usize;
        let mut samples = vec![0f32; n];
        let period = 60.0 / bpm;
        let mut seed = 99u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        };
        let mut k = 0usize;
        loop {
            let t0 = k as f64 * period / 4.0;
            if t0 >= seconds {
                break;
            }
            let start = (t0 * sr as f64) as usize;
            // Hat: bright noise (first difference of white noise) on every 16th, the off-beat 8th accented
            // and longer (open hat).
            let open = k % 4 == 2;
            let (amp, len, decay) = if open {
                (1.6, 0.12, 25.0)
            } else {
                (0.8, 0.03, 120.0)
            };
            let mut last = 0.0;
            for i in 0..(sr as f32 * len) as usize {
                if start + i >= n {
                    break;
                }
                let t = i as f32 / sr as f32;
                let w = noise();
                samples[start + i] += amp * (w - last) * (-t * decay).exp();
                last = w;
            }
            if k.is_multiple_of(4) {
                for i in 0..(sr as usize / 4) {
                    if start + i >= n {
                        break;
                    }
                    let t = i as f64 / sr as f64;
                    samples[start + i] +=
                        (0.6 * (-t * 14.0).exp() * (2.0 * std::f64::consts::PI * 55.0 * t).sin())
                            as f32;
                }
            }
            k += 1;
        }
        let a = analyze_beats(&Pcm {
            sample_rate: sr,
            samples,
        });
        let period_ms = period * 1000.0;
        let ratio = a.bpm / bpm;
        assert!(
            (ratio - 1.0).abs() < 0.02 || (ratio - 0.5).abs() < 0.01,
            "bpm {}",
            a.bpm
        );
        let off: Vec<f64> = a
            .beats_ms
            .iter()
            .map(|b| {
                let rel = *b as f64 / period_ms;
                (rel - rel.round()).abs() * period_ms
            })
            .collect();
        let on_kick = off.iter().filter(|e| **e < 30.0).count();
        assert!(
            on_kick * 10 >= off.len() * 9,
            "only {on_kick}/{} beats on the kicks: {:?}",
            off.len(),
            &a.beats_ms[..a.beats_ms.len().min(12)]
        );
    }

    #[test]
    fn noise_has_no_confident_tempo() {
        let mut pcm = click_track(22_050, 120.0, 10.0, 100.0); // offset past the end: no clicks
        for s in pcm.samples.iter_mut() {
            *s *= 50.0;
        }
        let a = analyze_beats(&pcm);
        assert!(a.confidence < 0.3, "confidence {}", a.confidence);
    }

    #[test]
    fn too_short_input() {
        let a = analyze_beats(&Pcm {
            sample_rate: 22_050,
            samples: vec![0.0; 100],
        });
        assert_eq!(a.bpm, 0.0);
        assert!(a.beats_ms.is_empty());
    }
}
