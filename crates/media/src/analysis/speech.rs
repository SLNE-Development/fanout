//! Cheap voice-activity estimate: is someone *speaking* in a piece of audio, as opposed to a steady
//! tone, hum, noise or room tone? Used to decide whether transcription (slow) is worth it.
//!
//! Per 32 ms frame (Hann FFT) a frame is *voice-like* when
//! - most of its energy lies in the speech band (300–3400 Hz),
//! - the band is not flat (white/pink noise has spectral flatness near 1),
//! - the band is not a single tone (the strongest bin holds less than half of the band energy),
//! - and it is not silent.
//!
//! Speech also comes in syllables: its band energy rises and falls several times per second. Steady
//! sounds that pass the frame tests (an organ chord, a synth pad) are rejected by requiring, per one-second
//! window, a spread of the band level (std. dev. in dB) of at least `MIN_MODULATION_DB`.

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex};
use serde::{Deserialize, Serialize};

use super::pcm::Pcm;

const FRAME_MS: f64 = 32.0;
const BAND: (f64, f64) = (300.0, 3400.0);
const MIN_BAND_SHARE: f64 = 0.45;
const MAX_FLATNESS: f64 = 0.45;
const MAX_PEAK_SHARE: f64 = 0.9;
/// Frames quieter than this (dBFS, band energy) are silence.
const MIN_LEVEL_DB: f64 = -55.0;
const MIN_MODULATION_DB: f64 = 8.0;
/// A one-second window counts as speech when at least this share of its frames is voice-like.
const MIN_VOICED_SHARE: f64 = 0.3;
const DIP_DB: f64 = 20.0;
const MIN_DIP_SHARE: f64 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpeechEstimate {
    /// Share of one-second windows that contain speech, 0..1.
    pub ratio: f64,
    /// Share of voice-like frames overall (before the syllable check), 0..1.
    pub voiced_frames: f64,
}

impl SpeechEstimate {
    /// "Someone speaks here" – the threshold make-video uses before transcribing.
    pub fn has_speech(&self) -> bool {
        self.ratio >= 0.2
    }
}

/// Speech estimate of mono PCM (any sample rate ≥ 8 kHz).
pub fn estimate_speech(pcm: &Pcm) -> SpeechEstimate {
    let sr = pcm.sample_rate as f64;
    let n = ((sr * FRAME_MS / 1000.0) as usize)
        .next_power_of_two()
        .max(64);
    let none = SpeechEstimate {
        ratio: 0.0,
        voiced_frames: 0.0,
    };
    if pcm.samples.len() < n || sr < 8000.0 {
        return none;
    }
    let fft: Arc<dyn Fft<f32>> = FftPlanner::new().plan_fft_forward(n);
    let window: Vec<f32> = (0..n)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
        .collect();
    let bin_hz = sr / n as f64;
    let lo = (BAND.0 / bin_hz).ceil() as usize;
    let hi = ((BAND.1 / bin_hz).floor() as usize).min(n / 2);
    let hop = n / 2;
    let mut buf = vec![Complex::new(0f32, 0f32); n];
    // (voice-like, full-band level dB) per frame
    let mut frames: Vec<(bool, f64)> = Vec::new();
    let mut start = 0;
    while start + n <= pcm.samples.len() {
        for (i, b) in buf.iter_mut().enumerate() {
            *b = Complex::new(pcm.samples[start + i] * window[i], 0.0);
        }
        fft.process(&mut buf);
        let power: Vec<f64> = buf[..=n / 2].iter().map(|c| c.norm_sqr() as f64).collect();
        let total: f64 = power[1..].iter().sum::<f64>() + 1e-20;
        let band = &power[lo..=hi];
        let band_sum: f64 = band.iter().sum::<f64>() + 1e-20;
        // Level relative to a full-scale sine in this window (sum of the Hann window squared / 2 …):
        // only used against a fixed threshold, so a rough normalisation is enough.
        let norm = (n as f64 * n as f64) / 8.0;
        let level_db = 10.0 * (band_sum / norm).log10();
        let share = band_sum / total;
        let geo = band.iter().map(|p| (p + 1e-20).ln()).sum::<f64>() / band.len() as f64;
        let flatness = geo.exp() / (band_sum / band.len() as f64);
        // Tonal check on 3-bin groups (a pure tone leaks into its neighbours with the Hann window).
        let peak = band
            .windows(3)
            .map(|w| w.iter().sum::<f64>())
            .fold(0.0, f64::max);
        let peak_share = peak / band_sum;
        let voiced = level_db > MIN_LEVEL_DB
            && share > MIN_BAND_SHARE
            && flatness < MAX_FLATNESS
            && peak_share < MAX_PEAK_SHARE;
        // Syllable checks use the full-band level: a bass line or kick keeps it up between notes, a voice
        // does not.
        let full_db = 10.0 * (total / norm).log10();
        frames.push((voiced, full_db.max(-100.0)));
        start += hop;
    }
    if frames.is_empty() {
        return none;
    }
    let per_window = ((1000.0 / (hop as f64 * 1000.0 / sr)).round() as usize).max(1);
    let mut windows = 0usize;
    let mut speech = 0usize;
    for w in frames.chunks(per_window) {
        if w.len() < per_window / 2 {
            continue;
        }
        windows += 1;
        let voiced = w.iter().filter(|f| f.0).count() as f64 / w.len() as f64;
        let mean = w.iter().map(|f| f.1).sum::<f64>() / w.len() as f64;
        let std = (w.iter().map(|f| (f.1 - mean).powi(2)).sum::<f64>() / w.len() as f64).sqrt();
        // Gaps between syllables/words: frames far below the loudest one. Music (even plucky pop) keeps
        // sounding between its notes; measured on renders: speech median 35 % of frames, music ≤ 6 %.
        let max = w.iter().map(|f| f.1).fold(f64::MIN, f64::max);
        let dips = w.iter().filter(|f| f.1 < max - DIP_DB).count() as f64 / w.len() as f64;
        if voiced >= MIN_VOICED_SHARE && std >= MIN_MODULATION_DB && dips >= MIN_DIP_SHARE {
            speech += 1;
        }
    }
    SpeechEstimate {
        ratio: if windows == 0 {
            0.0
        } else {
            speech as f64 / windows as f64
        },
        voiced_frames: frames.iter().filter(|f| f.0).count() as f64 / frames.len() as f64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 16_000;

    fn pcm(mut f: impl FnMut(f64) -> f64, seconds: f64) -> Pcm {
        Pcm {
            sample_rate: SR,
            samples: (0..(SR as f64 * seconds) as usize)
                .map(|i| f(i as f64 / SR as f64) as f32)
                .collect(),
        }
    }

    fn noise(seed: &mut u32) -> f64 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 8) as f64 / (1u32 << 24) as f64 - 0.5
    }

    /// Crude vowel: 120 Hz glottal pulse train through two formant resonances, gated into ~4
    /// syllables per second with short pauses.
    fn speechlike(seconds: f64) -> Pcm {
        let sr = SR as f64;
        let n = (sr * seconds) as usize;
        let mut out = vec![0f32; n];
        let (mut y1, mut y2, mut z1, mut z2) = (0.0, 0.0, 0.0, 0.0);
        let reson = |f: f64, bw: f64| {
            let r = (-std::f64::consts::PI * bw / sr).exp();
            (2.0 * r * (std::f64::consts::TAU * f / sr).cos(), -r * r)
        };
        for (i, o) in out.iter_mut().enumerate() {
            let t = i as f64 / sr;
            // Formants glide between syllables (a – i – o …).
            let syl = (t * 4.0).floor() as usize;
            let (f1, f2) = [
                (800.0, 1200.0),
                (300.0, 2300.0),
                (500.0, 900.0),
                (650.0, 1700.0),
            ][syl % 4];
            let pitch = 120.0 + 15.0 * (t * 3.0).sin();
            let pulse = if (t * pitch).fract() < pitch / sr {
                1.0
            } else {
                0.0
            };
            let (a1, b1) = reson(f1, 90.0);
            let y = pulse + a1 * y1 + b1 * y2;
            y2 = y1;
            y1 = y;
            let (a2, b2) = reson(f2, 120.0);
            let z = y + a2 * z1 + b2 * z2;
            z2 = z1;
            z1 = z;
            let phase = (t * 4.0).fract();
            let gate = if phase < 0.75 {
                (std::f64::consts::PI * phase / 0.75).sin()
            } else {
                0.0
            };
            *o = (0.02 * z * gate) as f32;
        }
        let peak = out.iter().fold(0f32, |m, v| m.max(v.abs())).max(1e-9);
        for o in &mut out {
            *o *= 0.5 / peak;
        }
        Pcm {
            sample_rate: SR,
            samples: out,
        }
    }

    #[test]
    fn steady_tones_and_noise_are_not_speech() {
        let sine = estimate_speech(&pcm(
            |t| 0.3 * (std::f64::consts::TAU * 440.0 * t).sin(),
            6.0,
        ));
        assert!(sine.ratio < 0.05, "sine {sine:?}");
        let mut s = 7;
        let white = estimate_speech(&pcm(|_| 0.2 * noise(&mut s), 6.0));
        assert!(white.ratio < 0.05, "noise {white:?}");
        let chord = estimate_speech(&pcm(
            |t| {
                [220.0, 277.0, 330.0, 440.0, 554.0]
                    .iter()
                    .map(|f| 0.08 * (std::f64::consts::TAU * f * t).sin())
                    .sum()
            },
            6.0,
        ));
        assert!(chord.ratio < 0.05, "chord {chord:?}");
        // Sidechain-pumped pad (rises and falls twice per beat, never goes quiet): music, not syllables.
        let pumped = estimate_speech(&pcm(
            |t| {
                let pump = 0.3 + 0.7 * (t * 4.0).fract();
                pump * [330.0, 415.0, 494.0, 660.0, 990.0, 1320.0]
                    .iter()
                    .map(|f| 0.06 * (std::f64::consts::TAU * f * t).sin())
                    .sum::<f64>()
            },
            6.0,
        ));
        assert!(pumped.ratio < 0.05, "pumped {pumped:?}");
        let silence = estimate_speech(&pcm(|_| 0.0, 3.0));
        assert_eq!(silence.ratio, 0.0);
    }

    #[test]
    fn syllabic_voiced_sound_is_speech() {
        let e = estimate_speech(&speechlike(6.0));
        assert!(e.has_speech(), "{e:?}");
        assert!(e.ratio > 0.6, "{e:?}");
    }
}
