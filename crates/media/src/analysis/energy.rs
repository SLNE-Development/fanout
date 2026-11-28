//! Audio energy envelope (RMS per hop).

use serde::{Deserialize, Serialize};

use super::pcm::Pcm;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnergyEnvelope {
    /// Distance between values in ms.
    pub hop_ms: u64,
    /// RMS level per hop in dBFS (floor -90).
    pub rms_db: Vec<f32>,
    /// Same values mapped to `0..=1` between the 5th percentile and the maximum.
    pub normalized: Vec<f32>,
}

impl EnergyEnvelope {
    /// Normalised energy at a time (nearest hop).
    pub fn at(&self, ms: u64) -> f32 {
        let i = (ms / self.hop_ms.max(1)) as usize;
        self.normalized.get(i).copied().unwrap_or(0.0)
    }

    /// Mean normalised energy over `[start, end)`.
    pub fn mean(&self, start_ms: u64, end_ms: u64) -> f32 {
        let hop = self.hop_ms.max(1);
        let a = (start_ms / hop) as usize;
        let b = (end_ms.div_ceil(hop) as usize).min(self.normalized.len());
        if b <= a {
            return 0.0;
        }
        self.normalized[a..b].iter().sum::<f32>() / (b - a) as f32
    }
}

/// Computes the RMS envelope with a window of `hop_ms` (no overlap).
pub fn energy_envelope(pcm: &Pcm, hop_ms: u64) -> EnergyEnvelope {
    let hop = ((pcm.sample_rate as u64 * hop_ms.max(1)) / 1000).max(1) as usize;
    let rms_db: Vec<f32> = pcm
        .samples
        .chunks(hop)
        .map(|c| {
            let ms = c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32;
            (10.0 * ms.max(1e-9).log10()).max(-90.0)
        })
        .collect();
    let mut sorted = rms_db.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let lo = sorted.get(sorted.len() / 20).copied().unwrap_or(-90.0);
    let hi = sorted.last().copied().unwrap_or(-90.0);
    let span = (hi - lo).max(1e-3);
    let normalized = rms_db
        .iter()
        .map(|v| ((v - lo) / span).clamp(0.0, 1.0))
        .collect();
    EnergyEnvelope {
        hop_ms: hop_ms.max(1),
        rms_db,
        normalized,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loud_part_is_louder() {
        let sr = 8000;
        let mut samples = vec![0.001f32; sr as usize];
        samples.extend((0..sr).map(|i| 0.5 * (i as f32 * 0.3).sin()));
        let env = energy_envelope(
            &Pcm {
                sample_rate: sr,
                samples,
            },
            100,
        );
        assert_eq!(env.rms_db.len(), 20);
        assert!(env.rms_db[15] > env.rms_db[5] + 30.0);
        assert!(env.mean(1000, 2000) > 0.9);
        assert!(env.mean(0, 1000) < 0.1);
        assert!(env.at(1500) > 0.9);
    }
}
