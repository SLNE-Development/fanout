//! Encoding presets for the target platforms.

use serde::{Deserialize, Serialize};

use crate::project::Canvas;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// YouTube upload: canvas size, H.264 High, bitrate by resolution/frame rate, AAC 320k.
    Youtube,
    /// YouTube Shorts: 1080x1920, ≤ 60 fps, ≤ 3 min.
    Shorts,
    /// Instagram Reels: 1080x1920, ≤ 60 fps, ≤ 15 min.
    Reels,
    /// TikTok: 1080x1920, ≤ 60 fps, ≤ 10 min.
    Tiktok,
    /// High-quality master: canvas size, CRF 16 slow, AAC 320k.
    Master,
    /// Fast low-resolution preview (longest side 640, ≤ 30 fps, ultrafast, no two-pass loudnorm).
    Preview,
}

impl Preset {
    pub fn all() -> [Preset; 6] {
        [
            Preset::Youtube,
            Preset::Shorts,
            Preset::Reels,
            Preset::Tiktok,
            Preset::Master,
            Preset::Preview,
        ]
    }
}

/// Concrete encoder settings derived from a preset and the project canvas.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EncodeSettings {
    /// Size the graph is rendered at (preview renders smaller).
    pub work_width: u32,
    pub work_height: u32,
    pub fps: f64,
    /// Final output size; letterboxed/pillarboxed when the canvas aspect differs.
    pub out_width: u32,
    pub out_height: u32,
    pub video_args: Vec<String>,
    pub audio_args: Vec<String>,
    /// Platform upload limit, used for warnings only.
    pub max_duration_ms: Option<u64>,
    pub two_pass_loudnorm: bool,
}

fn even(v: f64) -> u32 {
    ((v / 2.0).round() as u32 * 2).max(2)
}

/// YouTube's recommended SDR upload bitrates (Mbit/s) by the short side of the frame.
pub fn youtube_bitrate_mbps(width: u32, height: u32, fps: f64) -> f64 {
    let p = width.min(height);
    let high_fps = fps > 31.0;
    let (std, high) = match p {
        p if p >= 2160 => (35.0, 53.0),
        p if p >= 1440 => (16.0, 24.0),
        p if p >= 1080 => (8.0, 12.0),
        p if p >= 720 => (5.0, 7.5),
        p if p >= 480 => (2.5, 4.0),
        _ => (1.0, 1.5),
    };
    if high_fps { high } else { std }
}

fn x264(preset: &str, rate: Rate, fps: f64) -> Vec<String> {
    let gop = (fps / 2.0).round().max(1.0) as u32;
    let mut a: Vec<String> = [
        "-c:v",
        "libx264",
        "-preset",
        preset,
        "-profile:v",
        "high",
        "-pix_fmt",
        "yuv420p",
        "-bf",
        "2",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push("-g".into());
    a.push(gop.to_string());
    match rate {
        Rate::Bitrate(mbps) => {
            a.extend([
                "-b:v".into(),
                format!("{}k", (mbps * 1000.0) as u32),
                "-maxrate".into(),
                format!("{}k", (mbps * 1500.0) as u32),
                "-bufsize".into(),
                format!("{}k", (mbps * 2000.0) as u32),
            ]);
        }
        Rate::Crf(crf) => {
            a.extend(["-crf".into(), crf.to_string()]);
        }
    }
    a
}

#[derive(Clone, Copy)]
enum Rate {
    Bitrate(f64),
    Crf(u32),
}

fn aac(kbps: u32) -> Vec<String> {
    vec![
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        format!("{kbps}k"),
        "-ar".into(),
        "48000".into(),
        "-ac".into(),
        "2".into(),
    ]
}

impl Preset {
    pub fn settings(&self, canvas: &Canvas) -> EncodeSettings {
        let vertical = |max_fps: f64, mbps: f64, max_ms: u64| {
            let fps = canvas.fps.min(max_fps);
            EncodeSettings {
                work_width: canvas.width,
                work_height: canvas.height,
                fps,
                out_width: 1080,
                out_height: 1920,
                video_args: x264("medium", Rate::Bitrate(mbps), fps),
                audio_args: aac(256),
                max_duration_ms: Some(max_ms),
                two_pass_loudnorm: true,
            }
        };
        match self {
            Preset::Youtube => {
                let fps = canvas.fps.min(60.0);
                let mbps = youtube_bitrate_mbps(canvas.width, canvas.height, fps);
                EncodeSettings {
                    work_width: canvas.width,
                    work_height: canvas.height,
                    fps,
                    out_width: canvas.width,
                    out_height: canvas.height,
                    video_args: x264("medium", Rate::Bitrate(mbps), fps),
                    audio_args: aac(320),
                    max_duration_ms: Some(12 * 3600 * 1000),
                    two_pass_loudnorm: true,
                }
            }
            Preset::Shorts => vertical(
                60.0,
                youtube_bitrate_mbps(1080, 1920, canvas.fps.min(60.0)),
                3 * 60 * 1000,
            ),
            Preset::Reels => vertical(60.0, 8.0, 15 * 60 * 1000),
            Preset::Tiktok => vertical(60.0, 10.0, 10 * 60 * 1000),
            Preset::Master => EncodeSettings {
                work_width: canvas.width,
                work_height: canvas.height,
                fps: canvas.fps,
                out_width: canvas.width,
                out_height: canvas.height,
                video_args: x264("slow", Rate::Crf(16), canvas.fps),
                audio_args: aac(320),
                max_duration_ms: None,
                two_pass_loudnorm: true,
            },
            Preset::Preview => {
                let scale = (640.0 / canvas.width.max(canvas.height) as f64).min(1.0);
                let (w, h) = (
                    even(canvas.width as f64 * scale),
                    even(canvas.height as f64 * scale),
                );
                let fps = canvas.fps.min(30.0);
                let mut video = x264("ultrafast", Rate::Crf(30), fps);
                // Baseline-ish for quick decode in the WebView.
                if let Some(i) = video.iter().position(|a| a == "high") {
                    video[i] = "main".into();
                }
                EncodeSettings {
                    work_width: w,
                    work_height: h,
                    fps,
                    out_width: w,
                    out_height: h,
                    video_args: video,
                    audio_args: aac(96),
                    max_duration_ms: None,
                    two_pass_loudnorm: false,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitrates() {
        assert_eq!(youtube_bitrate_mbps(1920, 1080, 30.0), 8.0);
        assert_eq!(youtube_bitrate_mbps(1920, 1080, 60.0), 12.0);
        assert_eq!(youtube_bitrate_mbps(3840, 2160, 25.0), 35.0);
        assert_eq!(youtube_bitrate_mbps(1280, 720, 30.0), 5.0);
        assert_eq!(youtube_bitrate_mbps(1080, 1920, 30.0), 8.0);
    }

    #[test]
    fn vertical_presets_are_1080x1920() {
        let c = Canvas {
            width: 1920,
            height: 1080,
            fps: 120.0,
        };
        for p in [Preset::Shorts, Preset::Reels, Preset::Tiktok] {
            let s = p.settings(&c);
            assert_eq!((s.out_width, s.out_height), (1080, 1920));
            assert_eq!(s.fps, 60.0);
            assert!(s.video_args.contains(&"libx264".to_string()));
        }
        let y = Preset::Youtube.settings(&c);
        assert_eq!((y.out_width, y.out_height), (1920, 1080));
        assert!(y.video_args.contains(&"12000k".to_string()));
    }

    #[test]
    fn preview_is_small() {
        let c = Canvas {
            width: 1080,
            height: 1920,
            fps: 60.0,
        };
        let s = Preset::Preview.settings(&c);
        assert_eq!((s.work_width, s.work_height), (360, 640));
        assert_eq!(s.fps, 30.0);
        assert!(!s.two_pass_loudnorm);
        let m = Preset::Master.settings(&c);
        assert!(m.video_args.contains(&"16".to_string()));
    }
}
