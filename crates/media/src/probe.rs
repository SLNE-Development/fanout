//! Media probing through `ffprobe -print_format json`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{MediaError, Result};
use crate::ffmpeg::Ffmpeg;
use crate::process::{self, CancellationToken};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
    Data,
    Attachment,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamInfo {
    pub index: u32,
    pub kind: StreamKind,
    pub codec: Option<String>,
    pub codec_long: Option<String>,
    pub profile: Option<String>,
    pub bit_rate: Option<u64>,
    pub duration_ms: Option<u64>,
    pub language: Option<String>,
    /// Attached pictures (cover art) are reported as video streams with this flag.
    pub attached_pic: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoInfo {
    pub index: u32,
    pub codec: Option<String>,
    pub profile: Option<String>,
    pub pix_fmt: Option<String>,
    /// Coded size as stored in the file.
    pub width: u32,
    pub height: u32,
    /// Size as displayed, i.e. after applying `rotation`.
    pub display_width: u32,
    pub display_height: u32,
    /// Clockwise rotation needed for display: 0, 90, 180 or 270.
    pub rotation: u32,
    pub fps: Option<f64>,
    pub bit_rate: Option<u64>,
    pub frame_count: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioInfo {
    pub index: u32,
    pub codec: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub channel_layout: Option<String>,
    pub bit_rate: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaInfo {
    pub path: PathBuf,
    pub duration_ms: u64,
    pub format_name: Option<String>,
    pub size_bytes: Option<u64>,
    pub bit_rate: Option<u64>,
    /// First real video stream (cover art excluded).
    pub video: Option<VideoInfo>,
    /// First audio stream.
    pub audio: Option<AudioInfo>,
    pub has_audio: bool,
    /// Still image (png/jpeg/webp …) rather than a video.
    pub is_image: bool,
    pub streams: Vec<StreamInfo>,
}

/// Probes a file. Works for video, audio and still images.
pub async fn probe(
    ff: &Ffmpeg,
    path: &Path,
    cancel: Option<&CancellationToken>,
) -> Result<MediaInfo> {
    let out = process::run(
        &ff.ffprobe,
        [
            "-v".as_ref(),
            "error".as_ref(),
            "-print_format".as_ref(),
            "json".as_ref(),
            "-show_format".as_ref(),
            "-show_streams".as_ref(),
            crate::paths::INPUT_GUARD[0].as_ref(),
            crate::paths::INPUT_GUARD[1].as_ref(),
            "-i".as_ref(),
            crate::paths::file_url(path).as_os_str(),
        ],
        cancel,
    )
    .await?;
    parse_probe_json(path, &out.stdout)
}

#[derive(Deserialize)]
struct RawProbe {
    #[serde(default)]
    streams: Vec<RawStream>,
    format: Option<RawFormat>,
}

#[derive(Deserialize)]
struct RawFormat {
    format_name: Option<String>,
    duration: Option<String>,
    size: Option<String>,
    bit_rate: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawDisposition {
    #[serde(default)]
    attached_pic: i32,
}

#[derive(Deserialize)]
struct RawSideData {
    rotation: Option<f64>,
}

#[derive(Deserialize)]
struct RawStream {
    index: u32,
    codec_type: Option<String>,
    codec_name: Option<String>,
    codec_long_name: Option<String>,
    profile: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<String>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
    channel_layout: Option<String>,
    bit_rate: Option<String>,
    duration: Option<String>,
    nb_frames: Option<String>,
    #[serde(default)]
    disposition: RawDisposition,
    #[serde(default)]
    tags: std::collections::HashMap<String, String>,
    #[serde(default)]
    side_data_list: Vec<RawSideData>,
}

fn num<T: std::str::FromStr>(s: &Option<String>) -> Option<T> {
    s.as_deref().and_then(|v| v.trim().parse().ok())
}

fn secs_to_ms(s: &Option<String>) -> Option<u64> {
    num::<f64>(s)
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| (v * 1000.0).round() as u64)
}

/// Parses `"30000/1001"` style rates.
pub(crate) fn parse_rate(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/').unwrap_or((s, "1"));
    let n: f64 = n.trim().parse().ok()?;
    let d: f64 = d.trim().parse().ok()?;
    (d != 0.0 && n > 0.0).then(|| n / d)
}

const IMAGE_CODECS: &[&str] = &[
    "png", "mjpeg", "webp", "bmp", "gif", "tiff", "jpegls", "jpeg2000",
];
const IMAGE_FORMATS: &[&str] = &[
    "image2",
    "png_pipe",
    "jpeg_pipe",
    "webp_pipe",
    "bmp_pipe",
    "tiff_pipe",
];

pub(crate) fn parse_probe_json(path: &Path, json: &[u8]) -> Result<MediaInfo> {
    let raw: RawProbe = serde_json::from_slice(json).map_err(|e| MediaError::Parse {
        what: "ffprobe output",
        detail: e.to_string(),
    })?;
    let format = raw.format;
    let mut streams = Vec::new();
    let mut video = None;
    let mut audio = None;
    let mut max_stream_ms = 0u64;
    for s in &raw.streams {
        let kind = match s.codec_type.as_deref() {
            Some("video") => StreamKind::Video,
            Some("audio") => StreamKind::Audio,
            Some("subtitle") => StreamKind::Subtitle,
            Some("data") => StreamKind::Data,
            Some("attachment") => StreamKind::Attachment,
            _ => StreamKind::Other,
        };
        let attached_pic = s.disposition.attached_pic == 1;
        let duration_ms = secs_to_ms(&s.duration);
        if !attached_pic {
            max_stream_ms = max_stream_ms.max(duration_ms.unwrap_or(0));
        }
        streams.push(StreamInfo {
            index: s.index,
            kind,
            codec: s.codec_name.clone(),
            codec_long: s.codec_long_name.clone(),
            profile: s.profile.clone(),
            bit_rate: num(&s.bit_rate),
            duration_ms,
            language: s.tags.get("language").cloned(),
            attached_pic,
        });
        if kind == StreamKind::Video && !attached_pic && video.is_none() {
            let rotation = rotation_of(s);
            let (w, h) = (s.width.unwrap_or(0), s.height.unwrap_or(0));
            let (dw, dh) = if rotation % 180 == 90 { (h, w) } else { (w, h) };
            let fps = s
                .avg_frame_rate
                .as_deref()
                .and_then(parse_rate)
                .or_else(|| s.r_frame_rate.as_deref().and_then(parse_rate));
            video = Some(VideoInfo {
                index: s.index,
                codec: s.codec_name.clone(),
                profile: s.profile.clone(),
                pix_fmt: s.pix_fmt.clone(),
                width: w,
                height: h,
                display_width: dw,
                display_height: dh,
                rotation,
                fps,
                bit_rate: num(&s.bit_rate),
                frame_count: num(&s.nb_frames),
            });
        }
        if kind == StreamKind::Audio && audio.is_none() {
            audio = Some(AudioInfo {
                index: s.index,
                codec: s.codec_name.clone(),
                sample_rate: num(&s.sample_rate),
                channels: s.channels,
                channel_layout: s.channel_layout.clone(),
                bit_rate: num(&s.bit_rate),
            });
        }
    }
    let format_name = format.as_ref().and_then(|f| f.format_name.clone());
    let duration_ms = format
        .as_ref()
        .and_then(|f| secs_to_ms(&f.duration))
        .unwrap_or(max_stream_ms);
    let is_image = video.as_ref().is_some_and(|v| {
        v.codec
            .as_deref()
            .is_some_and(|c| IMAGE_CODECS.contains(&c))
            && (format_name
                .as_deref()
                .is_some_and(|f| IMAGE_FORMATS.contains(&f))
                || v.frame_count.unwrap_or(1) <= 1 && duration_ms <= 100)
    }) && audio.is_none();
    Ok(MediaInfo {
        path: path.to_path_buf(),
        duration_ms,
        size_bytes: format.as_ref().and_then(|f| num(&f.size)),
        bit_rate: format.as_ref().and_then(|f| num(&f.bit_rate)),
        format_name,
        has_audio: audio.is_some(),
        video,
        audio,
        is_image,
        streams,
    })
}

fn rotation_of(s: &RawStream) -> u32 {
    // Display matrix rotation is counter-clockwise (e.g. -90 for portrait phone footage).
    if let Some(r) = s.side_data_list.iter().find_map(|d| d.rotation) {
        return normalize_rotation(-r);
    }
    if let Some(r) = s.tags.get("rotate").and_then(|r| r.parse::<f64>().ok()) {
        return normalize_rotation(r);
    }
    0
}

fn normalize_rotation(deg: f64) -> u32 {
    let q = ((deg / 90.0).round() as i64).rem_euclid(4);
    (q * 90) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "streams": [
        {"index":0,"codec_type":"video","codec_name":"h264","profile":"High","width":1920,"height":1080,
         "pix_fmt":"yuv420p","avg_frame_rate":"30000/1001","r_frame_rate":"30000/1001","duration":"12.012",
         "nb_frames":"360","bit_rate":"8000000",
         "side_data_list":[{"side_data_type":"Display Matrix","rotation":-90}]},
        {"index":1,"codec_type":"audio","codec_name":"aac","sample_rate":"48000","channels":2,
         "channel_layout":"stereo","duration":"12.000","tags":{"language":"deu"}},
        {"index":2,"codec_type":"video","codec_name":"mjpeg","width":300,"height":300,
         "disposition":{"attached_pic":1}}
      ],
      "format": {"format_name":"mov,mp4,m4a,3gp,3g2,mj2","duration":"12.012000","size":"1234","bit_rate":"8100000"}
    }"#;

    #[test]
    fn parses_video_with_rotation() {
        let info = parse_probe_json(Path::new("a.mp4"), SAMPLE.as_bytes()).unwrap();
        assert_eq!(info.duration_ms, 12012);
        let v = info.video.unwrap();
        assert_eq!(v.index, 0);
        assert_eq!(v.rotation, 90);
        assert_eq!((v.display_width, v.display_height), (1080, 1920));
        assert!((v.fps.unwrap() - 29.97).abs() < 0.01);
        assert!(info.has_audio);
        assert_eq!(info.audio.unwrap().sample_rate, Some(48000));
        assert_eq!(info.streams.len(), 3);
        assert!(info.streams[2].attached_pic);
        assert_eq!(info.streams[1].language.as_deref(), Some("deu"));
        assert!(!info.is_image);
    }

    #[test]
    fn parses_image() {
        let json = r#"{"streams":[{"index":0,"codec_type":"video","codec_name":"png","width":64,"height":32,
          "avg_frame_rate":"0/0","r_frame_rate":"25/1"}],"format":{"format_name":"png_pipe"}}"#;
        let info = parse_probe_json(Path::new("a.png"), json.as_bytes()).unwrap();
        assert!(info.is_image);
        assert_eq!(info.video.unwrap().fps, Some(25.0));
        assert!(!info.has_audio);
    }

    #[test]
    fn rotation_tags() {
        assert_eq!(normalize_rotation(-90.0), 270);
        assert_eq!(normalize_rotation(90.0), 90);
        assert_eq!(normalize_rotation(180.0), 180);
        assert_eq!(normalize_rotation(-270.0), 90);
        assert_eq!(parse_rate("0/0"), None);
        assert_eq!(parse_rate("25"), Some(25.0));
    }

    #[test]
    fn bad_json() {
        assert!(matches!(
            parse_probe_json(Path::new("x"), b"nope"),
            Err(MediaError::Parse { .. })
        ));
    }
}
