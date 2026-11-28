//! Decoding audio to mono f32 PCM through ffmpeg, for the pure-Rust analysers.

use std::path::Path;

use crate::error::{MediaError, Result};
use crate::ffmpeg::Ffmpeg;
use crate::process::{self, CancellationToken};

/// Sample rate used by the analysers (beats, energy). Enough for onsets, small in memory.
pub const ANALYSIS_SAMPLE_RATE: u32 = 22_050;

#[derive(Debug, Clone)]
pub struct Pcm {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

impl Pcm {
    pub fn duration_ms(&self) -> u64 {
        (self.samples.len() as u64 * 1000) / self.sample_rate.max(1) as u64
    }
}

/// Decodes the first audio stream of `path` to mono PCM. `range_ms` limits it to `(start, end)`.
pub async fn decode_mono(
    ff: &Ffmpeg,
    path: &Path,
    sample_rate: u32,
    range_ms: Option<(u64, u64)>,
    cancel: Option<&CancellationToken>,
) -> Result<Pcm> {
    let mut args: Vec<std::ffi::OsString> = vec!["-hide_banner".into(), "-nostdin".into()];
    if let Some((start, end)) = range_ms {
        args.push("-ss".into());
        args.push(crate::render::secs(start).into());
        args.push("-t".into());
        args.push(crate::render::secs(end.saturating_sub(start)).into());
    }
    args.push("-i".into());
    args.push(path.as_os_str().into());
    for a in ["-map", "0:a:0", "-vn", "-ac", "1", "-ar"] {
        args.push(a.into());
    }
    args.push(sample_rate.to_string().into());
    for a in ["-f", "f32le", "-acodec", "pcm_f32le", "pipe:1"] {
        args.push(a.into());
    }
    let out = process::run(&ff.ffmpeg, &args, cancel)
        .await
        .map_err(|e| match e {
            MediaError::ProcessFailed { stderr_tail, .. }
                if stderr_tail.contains("matches no streams") =>
            {
                MediaError::NoAudioStream(path.to_path_buf())
            }
            other => other,
        })?;
    let samples = out
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    Ok(Pcm {
        sample_rate,
        samples,
    })
}
