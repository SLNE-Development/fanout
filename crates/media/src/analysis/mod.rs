//! Media analysis: silence, loudness, energy, onsets/beats, scenes, frames, sharpness, moments.

pub mod beat;
pub mod energy;
pub mod filters;
pub mod frames;
pub mod moments;
pub mod pcm;
pub mod speech;

use std::path::Path;

use serde::{Deserialize, Serialize};

pub use beat::{BeatAnalysis, OnsetEnvelope, analyze_beats, onset_envelope};
pub use energy::{EnergyEnvelope, energy_envelope};
pub use filters::{
    Interval, Loudness, SceneChange, SilenceOptions, detect_scenes, detect_silence,
    measure_loudness,
};
pub use frames::{ImageFormat, extract_frame, laplacian_variance, sharpness_at};
pub use moments::{Moment, MomentOptions, interesting_moments};
pub use pcm::{ANALYSIS_SAMPLE_RATE, Pcm, decode_mono};
pub use speech::{SpeechEstimate, estimate_speech};

use crate::error::Result;
use crate::ffmpeg::Ffmpeg;
use crate::probe::{MediaInfo, probe};
use crate::process::{CancellationToken, Progress, ProgressFn, Stage, emit};

/// What [`analyze`] should compute.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnalyzeOptions {
    pub silence: Option<SilenceOptions>,
    pub loudness: bool,
    /// Envelope hop in ms; `None` skips the energy envelope.
    pub energy_hop_ms: Option<u64>,
    pub beats: bool,
    /// scdet threshold (0–100); `None` skips scene detection.
    pub scene_threshold: Option<f64>,
    pub moments: Option<MomentOptions>,
}

impl Default for AnalyzeOptions {
    fn default() -> Self {
        AnalyzeOptions {
            silence: Some(SilenceOptions::default()),
            loudness: true,
            energy_hop_ms: Some(50),
            beats: true,
            scene_threshold: Some(10.0),
            moments: Some(MomentOptions::default()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Analysis {
    pub info: MediaInfo,
    pub silences: Vec<Interval>,
    pub loudness: Option<Loudness>,
    pub energy: Option<EnergyEnvelope>,
    pub beats: Option<BeatAnalysis>,
    pub scenes: Vec<SceneChange>,
    pub moments: Vec<Moment>,
}

/// Runs the selected analyses on one file. Audio parts are skipped for files without audio,
/// scene detection for files without video.
pub async fn analyze(
    ff: &Ffmpeg,
    path: &Path,
    opts: AnalyzeOptions,
    progress: Option<ProgressFn>,
    cancel: Option<&CancellationToken>,
) -> Result<Analysis> {
    let step = |f: f64| {
        emit(
            progress.as_ref(),
            Progress {
                stage: Stage::Analyse,
                fraction: f,
                done: None,
                total: None,
            },
        )
    };
    step(0.0);
    let info = probe(ff, path, cancel).await?;
    let has_audio = info.has_audio;
    let has_video = info.video.is_some() && !info.is_image;

    let silences = match (opts.silence, has_audio) {
        (Some(s), true) => detect_silence(ff, path, s, info.duration_ms, cancel).await?,
        _ => Vec::new(),
    };
    step(0.2);
    let loudness = if opts.loudness && has_audio {
        Some(measure_loudness(ff, path, cancel).await?)
    } else {
        None
    };
    step(0.4);
    let needs_pcm = has_audio && (opts.energy_hop_ms.is_some() || opts.beats);
    let pcm = if needs_pcm {
        Some(decode_mono(ff, path, ANALYSIS_SAMPLE_RATE, None, cancel).await?)
    } else {
        None
    };
    let energy = match (&pcm, opts.energy_hop_ms) {
        (Some(p), Some(hop)) => Some(energy_envelope(p, hop)),
        _ => None,
    };
    let beats = match (&pcm, opts.beats) {
        (Some(p), true) => {
            let p = p.clone();
            Some(
                tokio::task::spawn_blocking(move || analyze_beats(&p))
                    .await
                    .map_err(|e| std::io::Error::other(e.to_string()))?,
            )
        }
        _ => None,
    };
    drop(pcm);
    step(0.6);
    let scenes = match (opts.scene_threshold, has_video) {
        (Some(t), true) => detect_scenes(ff, path, t, cancel).await?,
        _ => Vec::new(),
    };
    step(0.95);
    let moments = match opts.moments {
        Some(m) => interesting_moments(
            info.duration_ms,
            energy.as_ref(),
            &scenes,
            beats
                .as_ref()
                .map(|b| b.onsets_ms.as_slice())
                .unwrap_or(&[]),
            m,
        ),
        None => Vec::new(),
    };
    step(1.0);
    Ok(Analysis {
        info,
        silences,
        loudness,
        energy,
        beats,
        scenes,
        moments,
    })
}
