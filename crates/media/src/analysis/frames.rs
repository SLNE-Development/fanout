//! Frame extraction and sharpness scoring.

use std::ffi::OsString;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{MediaError, Result};
use crate::ffmpeg::Ffmpeg;
use crate::process::{self, CancellationToken};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    #[default]
    Jpeg,
    Png,
}

/// Width of the grey frame used for sharpness (keeps scores comparable across sources).
pub const SHARPNESS_WIDTH: u32 = 320;

fn frame_args(path: &Path, at_ms: u64, vf: &str) -> Vec<OsString> {
    let mut v: Vec<OsString> = vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-ss".into(),
        crate::render::secs(at_ms).into(),
    ];
    v.extend(crate::paths::input_args(path));
    v.extend::<[OsString; 5]>([
        "-frames:v".into(),
        "1".into(),
        "-an".into(),
        "-vf".into(),
        vf.into(),
    ]);
    v
}

/// Encodes the frame at `at_ms` as JPEG or PNG. `max_width` downsizes (keeps aspect, never upscales).
pub async fn extract_frame(
    ff: &Ffmpeg,
    path: &Path,
    at_ms: u64,
    format: ImageFormat,
    max_width: Option<u32>,
    cancel: Option<&CancellationToken>,
) -> Result<Vec<u8>> {
    let vf = match max_width {
        Some(w) => format!("scale='min({w},iw)':-2"),
        None => "null".to_string(),
    };
    let mut args = frame_args(path, at_ms, &vf);
    let codec = match format {
        ImageFormat::Jpeg => ["-c:v", "mjpeg", "-q:v", "3", "-pix_fmt", "yuvj420p"],
        ImageFormat::Png => [
            "-c:v",
            "png",
            "-pix_fmt",
            "rgb24",
            "-compression_level",
            "3",
        ],
    };
    for a in codec {
        args.push(a.into());
    }
    for a in ["-f", "image2pipe", "pipe:1"] {
        args.push(a.into());
    }
    let out = process::run(&ff.ffmpeg, &args, cancel).await?;
    if out.stdout.is_empty() {
        return Err(MediaError::NoVideoStream(path.to_path_buf()));
    }
    Ok(out.stdout)
}

/// Grey frame at `at_ms`, `SHARPNESS_WIDTH` wide. Returns `(pixels, width, height)`.
pub async fn grey_frame(
    ff: &Ffmpeg,
    path: &Path,
    at_ms: u64,
    cancel: Option<&CancellationToken>,
) -> Result<(Vec<u8>, u32, u32)> {
    let mut args = frame_args(
        path,
        at_ms,
        &format!("scale={SHARPNESS_WIDTH}:-2,format=gray"),
    );
    for a in ["-f", "rawvideo", "pipe:1"] {
        args.push(a.into());
    }
    let out = process::run(&ff.ffmpeg, &args, cancel).await?;
    let w = SHARPNESS_WIDTH;
    let h = (out.stdout.len() / w as usize) as u32;
    if h < 3 {
        return Err(MediaError::NoVideoStream(path.to_path_buf()));
    }
    let mut px = out.stdout;
    px.truncate((w * h) as usize);
    Ok((px, w, h))
}

/// Sharpness of the frame at `at_ms` (variance of the Laplacian). Higher = sharper; blurred or
/// motion-smeared frames score low. Typical values: < 50 blurry, > 300 crisp.
pub async fn sharpness_at(
    ff: &Ffmpeg,
    path: &Path,
    at_ms: u64,
    cancel: Option<&CancellationToken>,
) -> Result<f64> {
    let (px, w, h) = grey_frame(ff, path, at_ms, cancel).await?;
    Ok(laplacian_variance(&px, w as usize, h as usize))
}

/// Variance of the 4-neighbour Laplacian over the interior of a grey image.
pub fn laplacian_variance(gray: &[u8], width: usize, height: usize) -> f64 {
    if width < 3 || height < 3 || gray.len() < width * height {
        return 0.0;
    }
    let mut sum = 0f64;
    let mut sum_sq = 0f64;
    let mut n = 0f64;
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let c = gray[y * width + x] as f64;
            let l = gray[(y - 1) * width + x] as f64
                + gray[(y + 1) * width + x] as f64
                + gray[y * width + x - 1] as f64
                + gray[y * width + x + 1] as f64
                - 4.0 * c;
            sum += l;
            sum_sq += l * l;
            n += 1.0;
        }
    }
    let mean = sum / n;
    (sum_sq / n - mean * mean).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker(w: usize, h: usize, cell: usize) -> Vec<u8> {
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                if ((x / cell) + (y / cell)).is_multiple_of(2) {
                    230
                } else {
                    20
                }
            })
            .collect()
    }

    fn box_blur(px: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
        let mut out = vec![0u8; px.len()];
        for y in 0..h {
            for x in 0..w {
                let mut s = 0u32;
                let mut n = 0u32;
                for yy in y.saturating_sub(r)..(y + r + 1).min(h) {
                    for xx in x.saturating_sub(r)..(x + r + 1).min(w) {
                        s += px[yy * w + xx] as u32;
                        n += 1;
                    }
                }
                out[y * w + x] = (s / n) as u8;
            }
        }
        out
    }

    #[test]
    fn sharp_beats_blurred() {
        let (w, h) = (64, 48);
        let sharp = checker(w, h, 4);
        let blurred = box_blur(&sharp, w, h, 3);
        let flat = vec![128u8; w * h];
        let s = laplacian_variance(&sharp, w, h);
        let b = laplacian_variance(&blurred, w, h);
        assert!(s > 10.0 * b, "sharp {s} blurred {b}");
        assert_eq!(laplacian_variance(&flat, w, h), 0.0);
        assert_eq!(laplacian_variance(&[1, 2], 1, 2), 0.0);
    }
}
