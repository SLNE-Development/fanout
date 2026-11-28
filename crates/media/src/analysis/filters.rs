//! Analyses that run an ffmpeg filter and parse its log: silence, loudness, scene changes.

use std::ffi::OsString;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{MediaError, Result};
use crate::ffmpeg::Ffmpeg;
use crate::process::{self, CancellationToken};

/// Time interval in ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interval {
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SilenceOptions {
    /// Level below which audio counts as silent.
    pub noise_db: f32,
    /// Minimum length of a silent stretch.
    pub min_duration_ms: u64,
}

impl Default for SilenceOptions {
    fn default() -> Self {
        SilenceOptions {
            noise_db: -35.0,
            min_duration_ms: 400,
        }
    }
}

fn null_output(args: &mut Vec<OsString>) {
    for a in ["-f", "null", "-"] {
        args.push(a.into());
    }
}

fn input_args(path: &Path) -> Vec<OsString> {
    vec![
        "-hide_banner".into(),
        "-nostdin".into(),
        "-nostats".into(),
        "-i".into(),
        path.as_os_str().into(),
    ]
}

/// Silent stretches (silencedetect). A silence running to the end is closed at `duration_ms`.
pub async fn detect_silence(
    ff: &Ffmpeg,
    path: &Path,
    opts: SilenceOptions,
    duration_ms: u64,
    cancel: Option<&CancellationToken>,
) -> Result<Vec<Interval>> {
    let mut args = input_args(path);
    args.push("-vn".into());
    args.push("-af".into());
    args.push(
        format!(
            "silencedetect=noise={}dB:d={}",
            opts.noise_db,
            crate::render::secs(opts.min_duration_ms)
        )
        .into(),
    );
    null_output(&mut args);
    let out = process::run(&ff.ffmpeg, &args, cancel).await?;
    Ok(parse_silencedetect(&out.stderr, duration_ms))
}

fn value_after<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let i = line.find(key)? + key.len();
    line[i..].split_whitespace().next()
}

fn secs_to_ms(s: &str) -> Option<u64> {
    let v: f64 = s.trim_end_matches(',').parse().ok()?;
    v.is_finite().then(|| (v.max(0.0) * 1000.0).round() as u64)
}

pub(crate) fn parse_silencedetect(log: &str, duration_ms: u64) -> Vec<Interval> {
    let mut out = Vec::new();
    let mut open: Option<u64> = None;
    for line in log.lines() {
        if let Some(s) = value_after(line, "silence_start: ").and_then(secs_to_ms) {
            open = Some(s);
        } else if let Some(e) = value_after(line, "silence_end: ").and_then(secs_to_ms) {
            let start = open.take().unwrap_or(0);
            if e > start {
                out.push(Interval {
                    start_ms: start,
                    end_ms: e,
                });
            }
        }
    }
    if let Some(start) = open
        && duration_ms > start
    {
        out.push(Interval {
            start_ms: start,
            end_ms: duration_ms,
        });
    }
    out
}

/// EBU R128 measurement (via loudnorm's analysis pass).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Loudness {
    pub integrated_lufs: f64,
    pub true_peak_dbtp: f64,
    pub lra: f64,
    pub threshold_lufs: f64,
    /// `target_offset` from loudnorm (needed for the second pass).
    pub offset: f64,
}

/// Measures loudness of the first audio stream.
pub async fn measure_loudness(
    ff: &Ffmpeg,
    path: &Path,
    cancel: Option<&CancellationToken>,
) -> Result<Loudness> {
    let mut args = input_args(path);
    args.push("-vn".into());
    args.push("-af".into());
    args.push("loudnorm=I=-14:TP=-1.5:LRA=11:print_format=json".into());
    null_output(&mut args);
    let out = process::run(&ff.ffmpeg, &args, cancel).await?;
    parse_loudnorm_json(&out.stderr)
}

#[derive(Deserialize)]
struct RawLoudnorm {
    input_i: String,
    input_tp: String,
    input_lra: String,
    input_thresh: String,
    target_offset: String,
}

fn num(s: &str) -> f64 {
    // Silence yields "-inf"; keep it finite so it serialises.
    match s.trim().parse::<f64>() {
        Ok(v) if v.is_finite() => v,
        _ => -99.0,
    }
}

/// Extracts the JSON block that loudnorm prints at the end of the log.
pub(crate) fn parse_loudnorm_json(log: &str) -> Result<Loudness> {
    let start = log
        .rfind("[Parsed_loudnorm")
        .and_then(|i| log[i..].find('{').map(|j| i + j))
        .or_else(|| log.rfind("\"input_i\"").and_then(|i| log[..i].rfind('{')));
    let parse_err = || MediaError::Parse {
        what: "loudnorm output",
        detail: crate::process::stderr_tail(log, 4),
    };
    let start = start.ok_or_else(parse_err)?;
    let end = log[start..]
        .find('}')
        .map(|j| start + j + 1)
        .ok_or_else(parse_err)?;
    let raw: RawLoudnorm = serde_json::from_str(&log[start..end]).map_err(|_| parse_err())?;
    Ok(Loudness {
        integrated_lufs: num(&raw.input_i),
        true_peak_dbtp: num(&raw.input_tp),
        lra: num(&raw.input_lra),
        threshold_lufs: num(&raw.input_thresh),
        offset: num(&raw.target_offset),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SceneChange {
    pub at_ms: u64,
    /// scdet score, 0–100.
    pub score: f64,
}

/// Scene cuts via the `scdet` filter on a downscaled copy. `threshold` 0–100 (default ~10).
pub async fn detect_scenes(
    ff: &Ffmpeg,
    path: &Path,
    threshold: f64,
    cancel: Option<&CancellationToken>,
) -> Result<Vec<SceneChange>> {
    let mut args = input_args(path);
    args.push("-an".into());
    args.push("-vf".into());
    args.push(format!("scale=320:-2,scdet=threshold={threshold}").into());
    null_output(&mut args);
    let out = process::run(&ff.ffmpeg, &args, cancel).await?;
    Ok(parse_scdet(&out.stderr))
}

pub(crate) fn parse_scdet(log: &str) -> Vec<SceneChange> {
    log.lines()
        .filter_map(|line| {
            let score: f64 = value_after(line, "lavfi.scd.score: ")?
                .trim_end_matches(',')
                .parse()
                .ok()?;
            let at_ms = value_after(line, "lavfi.scd.time: ").and_then(secs_to_ms)?;
            Some(SceneChange { at_ms, score })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_log() {
        let log = "\
[silencedetect @ 0x1] silence_start: 1.2
[silencedetect @ 0x1] silence_end: 2.5 | silence_duration: 1.3
size=N/A time=00:00:05.00
[silencedetect @ 0x1] silence_start: 4.25
";
        assert_eq!(
            parse_silencedetect(log, 6000),
            vec![
                Interval {
                    start_ms: 1200,
                    end_ms: 2500
                },
                Interval {
                    start_ms: 4250,
                    end_ms: 6000
                }
            ]
        );
    }

    #[test]
    fn loudnorm_log() {
        let log = r#"
[Parsed_loudnorm_0 @ 0000020a]
{
	"input_i" : "-23.54",
	"input_tp" : "-4.01",
	"input_lra" : "6.30",
	"input_thresh" : "-34.10",
	"output_i" : "-14.20",
	"output_tp" : "-1.50",
	"output_lra" : "5.10",
	"output_thresh" : "-24.60",
	"normalization_type" : "dynamic",
	"target_offset" : "0.20"
}
"#;
        let l = parse_loudnorm_json(log).unwrap();
        assert_eq!(l.integrated_lufs, -23.54);
        assert_eq!(l.true_peak_dbtp, -4.01);
        assert_eq!(l.offset, 0.2);
        let silent = log.replace("-23.54", "-inf");
        assert_eq!(parse_loudnorm_json(&silent).unwrap().integrated_lufs, -99.0);
        assert!(parse_loudnorm_json("nothing").is_err());
    }

    #[test]
    fn scdet_log() {
        let log = "[scdet @ 0x55] lavfi.scd.score: 34.512, lavfi.scd.time: 2.002\n\
                   [scdet @ 0x55] lavfi.scd.score: 12.000, lavfi.scd.time: 5.5\nother line";
        assert_eq!(
            parse_scdet(log),
            vec![
                SceneChange {
                    at_ms: 2002,
                    score: 34.512
                },
                SceneChange {
                    at_ms: 5500,
                    score: 12.0
                }
            ]
        );
    }
}
