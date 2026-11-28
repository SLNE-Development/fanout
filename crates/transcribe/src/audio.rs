//! Decoding arbitrary media to 16 kHz mono f32 PCM through an ffmpeg binary.

use std::path::Path;
use std::process::Stdio;

use tokio::io::AsyncReadExt;

use crate::engine::SAMPLE_RATE;
use crate::{CancelToken, Result, TranscribeError};

/// Decodes the first audio stream of `input` with the ffmpeg binary at `ffmpeg` (the caller resolves the
/// path, see `fanout-media`). Returns 16 kHz mono f32 samples.
pub async fn decode_with_ffmpeg(
    ffmpeg: &Path,
    input: &Path,
    cancel: Option<&CancelToken>,
) -> Result<Vec<f32>> {
    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(input)
        .args(["-vn", "-map", "0:a:0", "-ac", "1", "-ar"])
        .arg(SAMPLE_RATE.to_string())
        .args(["-f", "f32le", "-acodec", "pcm_f32le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: no console flashing up in the Studio.
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| TranscribeError::FfmpegMissing {
        path: ffmpeg.to_path_buf(),
        detail: e.to_string(),
    })?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let err_task = tokio::spawn(async move {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s).await;
        s
    });

    let mut bytes = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        if cancel.is_some_and(|c| c.is_cancelled()) {
            let _ = child.kill().await;
            return Err(TranscribeError::Cancelled);
        }
        let n = stdout.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
    }
    let status = child.wait().await?;
    let stderr = err_task.await.unwrap_or_default();
    if !status.success() {
        if stderr.contains("matches no streams") || stderr.contains("does not contain any stream") {
            return Err(TranscribeError::NoAudio);
        }
        return Err(TranscribeError::Decode(stderr.trim().to_string()));
    }
    let pcm = pcm_from_f32le(&bytes);
    if pcm.is_empty() {
        return Err(TranscribeError::NoAudio);
    }
    Ok(pcm)
}

/// Interprets little-endian f32 bytes (trailing partial sample ignored).
pub fn pcm_from_f32le(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

/// Reads a 16 kHz WAV file (PCM 16-bit or IEEE float 32-bit, any channel count → downmixed to mono)
/// without ffmpeg, e.g. for microphone recordings made by the Studio.
pub fn pcm_from_wav(bytes: &[u8]) -> Result<Vec<f32>> {
    let bad = |m: &str| TranscribeError::Decode(format!("WAV: {m}"));
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad("not a RIFF/WAVE file"));
    }
    let mut pos = 12;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = &bytes[pos + 8..(pos + 8 + len).min(bytes.len())];
        if id == b"fmt " && body.len() >= 16 {
            let le16 = |o: usize| u16::from_le_bytes([body[o], body[o + 1]]);
            let mut format = le16(0);
            if format == 0xFFFE && body.len() >= 26 {
                format = le16(24); // WAVE_FORMAT_EXTENSIBLE: sub-format GUID starts with the tag
            }
            let rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            fmt = Some((format, le16(2), rate, le16(14)));
        } else if id == b"data" {
            let (format, channels, rate, bits) = fmt.ok_or_else(|| bad("data before fmt"))?;
            if rate != SAMPLE_RATE {
                return Err(bad(&format!(
                    "sample rate {rate} Hz, expected {SAMPLE_RATE} Hz"
                )));
            }
            let channels = channels.max(1) as usize;
            let samples: Vec<f32> = match (format, bits) {
                (1, 16) => body
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
                    .collect(),
                (3, 32) => pcm_from_f32le(body),
                _ => return Err(bad(&format!("unsupported format {format}/{bits} bit"))),
            };
            return Ok(samples
                .chunks_exact(channels)
                .map(|f| f.iter().sum::<f32>() / channels as f32)
                .collect());
        }
        pos += 8 + len + (len & 1);
    }
    Err(bad("no data chunk"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pcm16_stereo_wav() {
        let mut w = Vec::new();
        let data: Vec<i16> = vec![16384, 0, -32768, -32768];
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + 8u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes()); // PCM
        w.extend_from_slice(&2u16.to_le_bytes()); // stereo
        w.extend_from_slice(&16000u32.to_le_bytes());
        w.extend_from_slice(&(16000u32 * 4).to_le_bytes());
        w.extend_from_slice(&4u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&8u32.to_le_bytes());
        for s in data {
            w.extend_from_slice(&s.to_le_bytes());
        }
        assert_eq!(pcm_from_wav(&w).unwrap(), vec![0.25, -1.0]);
        assert!(pcm_from_wav(b"nope").is_err());
    }

    #[test]
    fn parses_le_floats() {
        let mut b = Vec::new();
        b.extend_from_slice(&0.5f32.to_le_bytes());
        b.extend_from_slice(&(-1.0f32).to_le_bytes());
        b.push(7);
        assert_eq!(pcm_from_f32le(&b), vec![0.5, -1.0]);
    }

    #[tokio::test]
    async fn missing_ffmpeg_is_reported() {
        let err = decode_with_ffmpeg(
            Path::new("definitely-not-ffmpeg-xyz"),
            Path::new("a.mp4"),
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, TranscribeError::FfmpegMissing { .. }));
    }
}
