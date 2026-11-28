//! "Interesting moments": windows ranked by audio energy, scene changes and onset density.

use serde::{Deserialize, Serialize};

use super::energy::EnergyEnvelope;
use super::filters::SceneChange;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MomentOptions {
    pub window_ms: u64,
    /// Maximum number of moments returned.
    pub count: usize,
    pub energy_weight: f32,
    pub scene_weight: f32,
    pub onset_weight: f32,
}

impl Default for MomentOptions {
    fn default() -> Self {
        MomentOptions {
            window_ms: 3000,
            count: 10,
            energy_weight: 0.55,
            scene_weight: 0.25,
            onset_weight: 0.2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    pub start_ms: u64,
    pub end_ms: u64,
    /// 0–1.
    pub score: f32,
    pub energy: f32,
    pub scene: f32,
    pub onsets: f32,
}

/// Scores sliding windows (half-window hop) and returns the best non-overlapping ones, best first.
pub fn interesting_moments(
    duration_ms: u64,
    energy: Option<&EnergyEnvelope>,
    scenes: &[SceneChange],
    onsets_ms: &[u64],
    opts: MomentOptions,
) -> Vec<Moment> {
    let win = opts.window_ms.max(100);
    if duration_ms == 0 {
        return Vec::new();
    }
    let hop = (win / 2).max(1);
    let mut windows = Vec::new();
    let mut start = 0;
    loop {
        let end = (start + win).min(duration_ms);
        windows.push((start, end));
        if end >= duration_ms {
            break;
        }
        start += hop;
    }
    let onset_counts: Vec<f32> = windows
        .iter()
        .map(|(a, b)| onsets_ms.iter().filter(|o| **o >= *a && **o < *b).count() as f32)
        .collect();
    let max_onsets = onset_counts.iter().cloned().fold(0.0f32, f32::max).max(1.0);
    let weight_sum = (opts.energy_weight + opts.scene_weight + opts.onset_weight).max(1e-6);
    let mut scored: Vec<Moment> = windows
        .iter()
        .zip(&onset_counts)
        .map(|(&(a, b), &oc)| {
            let e = energy.map(|en| en.mean(a, b)).unwrap_or(0.0);
            let sc = scenes
                .iter()
                .filter(|s| s.at_ms >= a && s.at_ms < b)
                .map(|s| (s.score / 50.0).min(1.0) as f32)
                .fold(0.0f32, f32::max);
            let on = oc / max_onsets;
            let score = (opts.energy_weight * e + opts.scene_weight * sc + opts.onset_weight * on)
                / weight_sum;
            Moment {
                start_ms: a,
                end_ms: b,
                score,
                energy: e,
                scene: sc,
                onsets: on,
            }
        })
        .collect();
    scored.sort_by(|x, y| y.score.total_cmp(&x.score));
    let mut out: Vec<Moment> = Vec::new();
    for m in scored {
        if out.len() >= opts.count {
            break;
        }
        if out
            .iter()
            .all(|o| m.end_ms <= o.start_ms || m.start_ms >= o.end_ms)
        {
            out.push(m);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loud_scene_wins() {
        let mut normalized = vec![0.1f32; 100];
        for v in normalized.iter_mut().take(70).skip(60) {
            *v = 1.0;
        }
        let env = EnergyEnvelope {
            hop_ms: 100,
            rms_db: vec![-30.0; 100],
            normalized,
        };
        let scenes = [SceneChange {
            at_ms: 6500,
            score: 60.0,
        }];
        let m = interesting_moments(
            10_000,
            Some(&env),
            &scenes,
            &[6100, 6200],
            MomentOptions {
                window_ms: 1000,
                count: 3,
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 3);
        assert_eq!(m[0].start_ms, 6000);
        assert!(m[0].score > m[1].score);
        for (i, a) in m.iter().enumerate() {
            for b in &m[i + 1..] {
                assert!(a.end_ms <= b.start_ms || a.start_ms >= b.end_ms);
            }
        }
        assert!(interesting_moments(0, None, &[], &[], MomentOptions::default()).is_empty());
    }
}
