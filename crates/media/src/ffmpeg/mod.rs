//! Locating, version-checking and (on demand) downloading ffmpeg/ffprobe.
//!
//! Search order: configured path → `<data_dir>/bin` → `PATH`.

mod download;

use std::path::{Path, PathBuf};

use serde::Serialize;

pub use download::{
    ArchiveKind, PinnedArchive, PinnedBuild, current_platform, download_ffmpeg, pinned_build,
    pinned_builds,
};

use crate::error::{MediaError, Result};
use crate::process::{CancellationToken, ProgressFn};

/// Oldest ffmpeg release the renderer and analysis are tested against.
pub const MIN_VERSION: (u32, u32) = (6, 0);

/// Where to look for ffmpeg.
#[derive(Debug, Clone, Default)]
pub struct LocateOptions {
    /// Path from the user's settings: either the ffmpeg binary itself (ffprobe is expected next to
    /// it) or a directory containing both.
    pub configured: Option<PathBuf>,
    /// App data directory; downloaded binaries live in `<data_dir>/bin`.
    pub data_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FfmpegOrigin {
    Configured,
    DataDir,
    Path,
}

/// Parsed `ffmpeg -version` banner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FfmpegVersion {
    /// Version token as printed, e.g. `n9.0.2-39-g7adfbe40dc`, `6.1.1-3ubuntu5`, `N-129349-g67240ca40f`.
    pub raw: String,
    /// `(major, minor)` for release builds; `None` for git snapshots (treated as new enough).
    pub release: Option<(u32, u32)>,
}

impl FfmpegVersion {
    pub fn parse(banner: &str) -> Option<FfmpegVersion> {
        let first = banner.lines().next()?;
        let raw = first
            .strip_prefix("ffmpeg version ")
            .or_else(|| first.strip_prefix("ffprobe version "))?
            .split_whitespace()
            .next()?
            .to_string();
        let trimmed = raw.trim_start_matches('n');
        let mut parts = trimmed.split(|c: char| !c.is_ascii_digit());
        let major = parts.next().and_then(|p| p.parse::<u32>().ok());
        let minor = parts
            .next()
            .and_then(|p| p.parse::<u32>().ok())
            .unwrap_or(0);
        // Snapshots: `N-12345-g…` (no digits first) or date-based `2025-01-02-git-…`.
        let release = match major {
            Some(m) if m < 1000 && !raw.starts_with('N') => Some((m, minor)),
            _ => None,
        };
        Some(FfmpegVersion { raw, release })
    }

    pub fn is_supported(&self) -> bool {
        match self.release {
            Some(v) => v >= MIN_VERSION,
            None => true,
        }
    }

    /// Major version (snapshots count as `u32::MAX`), used for feature switches.
    pub fn major(&self) -> u32 {
        self.release.map(|v| v.0).unwrap_or(u32::MAX)
    }
}

/// A usable ffmpeg/ffprobe pair.
#[derive(Debug, Clone, Serialize)]
pub struct Ffmpeg {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub version: FfmpegVersion,
    pub origin: FfmpegOrigin,
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// `<data_dir>/bin`, where [`download_ffmpeg`] puts the binaries.
pub fn bin_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("bin")
}

fn pair_in(dir: &Path) -> (PathBuf, PathBuf) {
    (dir.join(exe("ffmpeg")), dir.join(exe("ffprobe")))
}

fn candidates(opts: &LocateOptions) -> Vec<(FfmpegOrigin, PathBuf, PathBuf)> {
    let mut out = Vec::new();
    if let Some(c) = &opts.configured {
        if c.is_dir() {
            let (f, p) = pair_in(c);
            out.push((FfmpegOrigin::Configured, f, p));
        } else {
            let dir = c.parent().map(Path::to_path_buf).unwrap_or_default();
            out.push((
                FfmpegOrigin::Configured,
                c.clone(),
                dir.join(exe("ffprobe")),
            ));
        }
    }
    if let Some(d) = &opts.data_dir {
        let (f, p) = pair_in(&bin_dir(d));
        out.push((FfmpegOrigin::DataDir, f, p));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let (f, p) = pair_in(&dir);
            if f.is_file() {
                out.push((FfmpegOrigin::Path, f, p));
            }
        }
    }
    out
}

impl Ffmpeg {
    /// Finds ffmpeg/ffprobe without downloading anything. Candidates whose version is too old are
    /// skipped; if the only ones found are too old, [`MediaError::FfmpegTooOld`] is returned.
    pub async fn locate(opts: &LocateOptions) -> Result<Ffmpeg> {
        let mut searched = Vec::new();
        let mut too_old = None;
        for (origin, ffmpeg, ffprobe) in candidates(opts) {
            searched.push(ffmpeg.clone());
            if !ffmpeg.is_file() || !ffprobe.is_file() {
                continue;
            }
            let Ok(version) = query_version(&ffmpeg).await else {
                continue;
            };
            if !version.is_supported() {
                too_old = Some(version.raw);
                continue;
            }
            return Ok(Ffmpeg {
                ffmpeg,
                ffprobe,
                version,
                origin,
            });
        }
        match too_old {
            Some(found) => Err(MediaError::FfmpegTooOld {
                found,
                required: format!("{}.{}", MIN_VERSION.0, MIN_VERSION.1),
            }),
            None => Err(MediaError::FfmpegNotFound { searched }),
        }
    }

    /// Like [`Ffmpeg::locate`], but downloads the pinned build into `<data_dir>/bin` when nothing
    /// usable is found. Without a pinned build for this platform the original "not found" error is
    /// returned (wrapped as [`MediaError::UnsupportedPlatform`]).
    pub async fn ensure(
        opts: &LocateOptions,
        progress: Option<ProgressFn>,
        cancel: Option<&CancellationToken>,
    ) -> Result<Ffmpeg> {
        match Ffmpeg::locate(opts).await {
            Ok(f) => Ok(f),
            Err(e @ (MediaError::FfmpegNotFound { .. } | MediaError::FfmpegTooOld { .. })) => {
                let Some(data_dir) = &opts.data_dir else {
                    return Err(e);
                };
                download_ffmpeg(data_dir, progress, cancel).await?;
                Ffmpeg::locate(&LocateOptions {
                    configured: None,
                    data_dir: Some(data_dir.clone()),
                })
                .await
            }
            Err(e) => Err(e),
        }
    }

    /// Builds a pair from explicit paths (tests, CLI flags) after a version check.
    pub async fn from_paths(ffmpeg: PathBuf, ffprobe: PathBuf) -> Result<Ffmpeg> {
        let version = query_version(&ffmpeg).await?;
        if !version.is_supported() {
            return Err(MediaError::FfmpegTooOld {
                found: version.raw,
                required: format!("{}.{}", MIN_VERSION.0, MIN_VERSION.1),
            });
        }
        Ok(Ffmpeg {
            ffmpeg,
            ffprobe,
            version,
            origin: FfmpegOrigin::Configured,
        })
    }
}

/// Runs `<binary> -version` and parses the banner.
pub async fn query_version(binary: &Path) -> Result<FfmpegVersion> {
    let out = crate::process::run(binary, ["-hide_banner", "-version"], None).await;
    // `-hide_banner -version` still prints the version line; fall back to plain `-version`.
    let out = match out {
        Ok(o) => o,
        Err(_) => crate::process::run(binary, ["-version"], None).await?,
    };
    let text = String::from_utf8_lossy(&out.stdout);
    FfmpegVersion::parse(&text).ok_or_else(|| MediaError::Parse {
        what: "ffmpeg version",
        detail: text.lines().next().unwrap_or_default().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        let v = FfmpegVersion::parse("ffmpeg version n9.0.2-39-g7adfbe40dc Copyright (c)").unwrap();
        assert_eq!(v.release, Some((9, 0)));
        assert!(v.is_supported());
        let v = FfmpegVersion::parse("ffmpeg version 6.1.1-3ubuntu5 Copyright").unwrap();
        assert_eq!(v.release, Some((6, 1)));
        let v = FfmpegVersion::parse("ffmpeg version 4.4.2-0ubuntu0.22.04.1").unwrap();
        assert!(!v.is_supported());
        let v = FfmpegVersion::parse("ffmpeg version N-129349-g67240ca40f-20261128").unwrap();
        assert_eq!(v.release, None);
        assert!(v.is_supported());
        assert_eq!(v.major(), u32::MAX);
        let v = FfmpegVersion::parse("ffmpeg version 2025-01-02-git-abc-full_build").unwrap();
        assert_eq!(v.release, None);
        let v = FfmpegVersion::parse("ffprobe version 7.1 Copyright").unwrap();
        assert_eq!(v.release, Some((7, 1)));
        assert!(FfmpegVersion::parse("garbage").is_none());
    }
}
