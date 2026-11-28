//! Pinned ffmpeg downloads with SHA-256 verification and archive extraction.
//!
//! Sources:
//! - Windows x64 / Linux x64: BtbN FFmpeg-Builds (GPL, static), month-end autobuild release, which
//!   the project keeps long-term. Hashes match the release's `checksums.sha256` and GitHub's digest.
//! - macOS arm64 / x64: Martin Riedl's static builds (ffmpeg.martin-riedl.de, signed and notarised),
//!   release 9.1, hashes from the `.sha256` files published next to each archive.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::error::{MediaError, Result};
use crate::process::{CancellationToken, Progress, ProgressFn, Stage, emit};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    TarXz,
}

/// One archive to download; `binaries` are the file names to extract (any directory inside).
#[derive(Debug, Clone)]
pub struct PinnedArchive {
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
    pub kind: ArchiveKind,
    pub binaries: &'static [&'static str],
}

#[derive(Debug, Clone)]
pub struct PinnedBuild {
    /// `windows-x64`, `linux-x64`, `macos-arm64`, `macos-x64`.
    pub platform: &'static str,
    pub version: &'static str,
    pub license: &'static str,
    pub archives: &'static [PinnedArchive],
}

#[cfg(test)]
const BTBN: &str =
    "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-10-31-12-59";
#[cfg(test)]
const RIEDL: &str = "https://ffmpeg.martin-riedl.de/download/macos";

static BUILDS: &[PinnedBuild] = &[
    PinnedBuild {
        platform: "windows-x64",
        version: "n9.0.2-39-g7adfbe40dc",
        license: "GPL",
        archives: &[PinnedArchive {
            url: "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-10-31-12-59/ffmpeg-n9.0.2-39-g7adfbe40dc-win64-gpl-9.0.zip",
            sha256: "693f3e224bc184b40524a62ca47526cfebaf2504414021b92fe75f677ad868b9",
            size: 195_110_184,
            kind: ArchiveKind::Zip,
            binaries: &["ffmpeg.exe", "ffprobe.exe"],
        }],
    },
    PinnedBuild {
        platform: "linux-x64",
        version: "n9.0.2-39-g7adfbe40dc",
        license: "GPL",
        archives: &[PinnedArchive {
            url: "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-10-31-12-59/ffmpeg-n9.0.2-39-g7adfbe40dc-linux64-gpl-9.0.tar.xz",
            sha256: "73e29a56974ae5a651133a04584c7483b21afe941e17dc91d79814a758b608d3",
            size: 153_175_100,
            kind: ArchiveKind::TarXz,
            binaries: &["ffmpeg", "ffprobe"],
        }],
    },
    PinnedBuild {
        platform: "macos-arm64",
        version: "9.1",
        license: "GPL",
        archives: &[
            PinnedArchive {
                url: "https://ffmpeg.martin-riedl.de/download/macos/arm64/1795207104_9.1/ffmpeg.zip",
                sha256: "1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1",
                size: 28_623_086,
                kind: ArchiveKind::Zip,
                binaries: &["ffmpeg"],
            },
            PinnedArchive {
                url: "https://ffmpeg.martin-riedl.de/download/macos/arm64/1795207104_9.1/ffprobe.zip",
                sha256: "6ef2df5f575042923a28537ab37adf936f28bf3e7b85de23a1447ed447ec1dbd",
                size: 28_541_295,
                kind: ArchiveKind::Zip,
                binaries: &["ffprobe"],
            },
        ],
    },
    PinnedBuild {
        platform: "macos-x64",
        version: "9.1",
        license: "GPL",
        archives: &[
            PinnedArchive {
                url: "https://ffmpeg.martin-riedl.de/download/macos/amd64/1795212433_9.1/ffmpeg.zip",
                sha256: "35b3d82cccc2c1d644d49d15f5e57eb913a08ef68f798042c90eecec62c51f1e",
                size: 34_064_287,
                kind: ArchiveKind::Zip,
                binaries: &["ffmpeg"],
            },
            PinnedArchive {
                url: "https://ffmpeg.martin-riedl.de/download/macos/amd64/1795212433_9.1/ffprobe.zip",
                sha256: "41ca7b7cba7992e33f1da3f1bf54db8ec103a4d387b1bfac3162062e8b1074ad",
                size: 33_959_464,
                kind: ArchiveKind::Zip,
                binaries: &["ffprobe"],
            },
        ],
    },
];

/// All pinned builds (for documentation and tests).
pub fn pinned_builds() -> &'static [PinnedBuild] {
    BUILDS
}

/// Platform key of the running binary, e.g. `windows-x64`.
pub fn current_platform() -> String {
    let os = std::env::consts::OS;
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{os}-{arch}")
}

/// The pinned build for `platform`, if any.
pub fn pinned_build(platform: &str) -> Option<&'static PinnedBuild> {
    BUILDS.iter().find(|b| b.platform == platform)
}

/// Downloads, verifies and extracts the pinned build for this platform into `<data_dir>/bin`.
/// Returns the bin directory. Progress: download 0–90 %, extraction 90–100 %.
pub async fn download_ffmpeg(
    data_dir: &Path,
    progress: Option<ProgressFn>,
    cancel: Option<&CancellationToken>,
) -> Result<PathBuf> {
    let platform = current_platform();
    let build = pinned_build(&platform).ok_or(MediaError::UnsupportedPlatform { platform })?;
    install_build(build, data_dir, progress, cancel).await
}

pub(crate) async fn install_build(
    build: &PinnedBuild,
    data_dir: &Path,
    progress: Option<ProgressFn>,
    cancel: Option<&CancellationToken>,
) -> Result<PathBuf> {
    let bin = super::bin_dir(data_dir);
    let staging = bin.join(".download");
    tokio::fs::create_dir_all(&staging).await?;
    let total: u64 = build.archives.iter().map(|a| a.size).sum();
    let client = reqwest::Client::builder()
        .user_agent("fanout-media")
        .build()
        .map_err(|e| MediaError::Download(e.to_string()))?;

    let mut done = 0u64;
    let mut files = Vec::new();
    for (i, archive) in build.archives.iter().enumerate() {
        let path = staging.join(format!("archive-{i}"));
        fetch_verified(&client, archive, &path, cancel, |n| {
            emit(
                progress.as_ref(),
                Progress {
                    stage: Stage::Download,
                    fraction: 0.9 * (done + n) as f64 / total.max(1) as f64,
                    done: Some(done + n),
                    total: Some(total),
                },
            );
        })
        .await?;
        done += archive.size;
        files.push((archive.clone(), path));
    }

    let n = files.len();
    for (i, (archive, path)) in files.into_iter().enumerate() {
        emit(
            progress.as_ref(),
            Progress {
                stage: Stage::Extract,
                fraction: 0.9 + 0.1 * i as f64 / n as f64,
                done: None,
                total: None,
            },
        );
        let dest = bin.clone();
        tokio::task::spawn_blocking(move || extract(&archive, &path, &dest))
            .await
            .map_err(|e| MediaError::Archive(e.to_string()))??;
    }
    let _ = tokio::fs::remove_dir_all(&staging).await;
    emit(
        progress.as_ref(),
        Progress {
            stage: Stage::Extract,
            fraction: 1.0,
            done: None,
            total: None,
        },
    );
    Ok(bin)
}

async fn fetch_verified(
    client: &reqwest::Client,
    archive: &PinnedArchive,
    path: &Path,
    cancel: Option<&CancellationToken>,
    mut on_bytes: impl FnMut(u64),
) -> Result<()> {
    let resp = client
        .get(archive.url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| MediaError::Download(e.to_string()))?;
    let mut file = tokio::fs::File::create(path).await?;
    let mut hasher = Sha256::new();
    let mut stream = resp.bytes_stream();
    let mut n = 0u64;
    loop {
        let next = match cancel {
            Some(c) => tokio::select! {
                chunk = stream.next() => chunk,
                _ = c.cancelled() => {
                    drop(file);
                    let _ = tokio::fs::remove_file(path).await;
                    return Err(MediaError::Cancelled);
                }
            },
            None => stream.next().await,
        };
        let Some(chunk) = next else { break };
        let chunk = chunk.map_err(|e| MediaError::Download(e.to_string()))?;
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
        n += chunk.len() as u64;
        on_bytes(n);
    }
    file.flush().await?;
    drop(file);
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(archive.sha256) {
        let _ = tokio::fs::remove_file(path).await;
        return Err(MediaError::ChecksumMismatch {
            file: archive
                .url
                .rsplit('/')
                .next()
                .unwrap_or(archive.url)
                .to_string(),
            expected: archive.sha256.to_string(),
            actual,
        });
    }
    Ok(())
}

fn file_name_of(entry_path: &str) -> &str {
    entry_path.rsplit(['/', '\\']).next().unwrap_or(entry_path)
}

fn write_binary(dest_dir: &Path, name: &str, mut reader: impl Read) -> Result<()> {
    std::fs::create_dir_all(dest_dir)?;
    let target = dest_dir.join(name);
    let tmp = dest_dir.join(format!(".{name}.part"));
    {
        let mut out = std::fs::File::create(&tmp)?;
        std::io::copy(&mut reader, &mut out)?;
        out.flush()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    if target.exists() {
        std::fs::remove_file(&target)?;
    }
    std::fs::rename(&tmp, &target)?;
    Ok(())
}

pub(crate) fn extract(archive: &PinnedArchive, path: &Path, dest_dir: &Path) -> Result<()> {
    let mut found: Vec<&str> = Vec::new();
    let file = std::fs::File::open(path)?;
    match archive.kind {
        ArchiveKind::Zip => {
            let mut zip =
                zip::ZipArchive::new(file).map_err(|e| MediaError::Archive(e.to_string()))?;
            for i in 0..zip.len() {
                let entry = zip
                    .by_index(i)
                    .map_err(|e| MediaError::Archive(e.to_string()))?;
                if entry.is_dir() {
                    continue;
                }
                let full = entry
                    .name()
                    .map_err(|e| MediaError::Archive(e.to_string()))?;
                let name = file_name_of(&full).to_string();
                if let Some(bin) = archive.binaries.iter().find(|b| **b == name) {
                    write_binary(dest_dir, bin, entry)?;
                    found.push(bin);
                }
            }
        }
        ArchiveKind::TarXz => {
            let reader = XzReader::new(std::io::BufReader::new(file));
            let mut tar = tar::Archive::new(reader);
            for entry in tar.entries()? {
                let entry = entry?;
                if !entry.header().entry_type().is_file() {
                    continue;
                }
                let name = file_name_of(&entry.path()?.to_string_lossy()).to_string();
                if let Some(bin) = archive.binaries.iter().find(|b| **b == name) {
                    write_binary(dest_dir, bin, entry)?;
                    found.push(bin);
                }
            }
        }
    }
    let missing: Vec<_> = archive
        .binaries
        .iter()
        .filter(|b| !found.contains(b))
        .collect();
    if !missing.is_empty() {
        return Err(MediaError::Archive(format!(
            "archive does not contain {missing:?}"
        )));
    }
    Ok(())
}

/// Streams an xz file: `lzma-rs` decompresses on a worker thread into a bounded channel.
struct XzReader {
    rx: mpsc::Receiver<std::io::Result<Vec<u8>>>,
    buf: Vec<u8>,
    pos: usize,
}

struct ChannelWriter(mpsc::SyncSender<std::io::Result<Vec<u8>>>);

impl Write for ChannelWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0
            .send(Ok(data.to_vec()))
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "reader gone"))?;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl XzReader {
    fn new<R: std::io::BufRead + Send + 'static>(mut input: R) -> XzReader {
        let (tx, rx) = mpsc::sync_channel(64);
        std::thread::spawn(move || {
            let mut writer = std::io::BufWriter::with_capacity(1 << 16, ChannelWriter(tx.clone()));
            let res = lzma_rs::xz_decompress(&mut input, &mut writer)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))
                .and_then(|_| writer.flush());
            if let Err(e) = res {
                let _ = tx.send(Err(e));
            }
        });
        XzReader {
            rx,
            buf: Vec::new(),
            pos: 0,
        }
    }
}

impl Read for XzReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.pos >= self.buf.len() {
            match self.rx.recv() {
                Ok(Ok(chunk)) => {
                    self.buf = chunk;
                    self.pos = 0;
                }
                Ok(Err(e)) => return Err(e),
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_platform_is_pinned() {
        for p in ["windows-x64", "linux-x64", "macos-arm64", "macos-x64"] {
            let b = pinned_build(p).expect(p);
            for a in b.archives {
                assert_eq!(a.sha256.len(), 64);
                assert!(a.url.starts_with("https://"));
                assert!(a.url.starts_with(BTBN) || a.url.starts_with(RIEDL));
            }
        }
        assert!(pinned_build("linux-riscv64").is_none());
    }

    #[test]
    fn extracts_zip_binaries() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("a.zip");
        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("build/bin/ffmpeg", opts).unwrap();
            w.write_all(b"one").unwrap();
            w.start_file("build/doc/readme", opts).unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap();
        }
        let archive = PinnedArchive {
            url: "https://example.invalid/a.zip",
            sha256: "",
            size: 0,
            kind: ArchiveKind::Zip,
            binaries: &["ffmpeg"],
        };
        let out = dir.path().join("bin");
        extract(&archive, &zip_path, &out).unwrap();
        assert_eq!(std::fs::read(out.join("ffmpeg")).unwrap(), b"one");
        assert!(!out.join("readme").exists());

        let missing = PinnedArchive {
            binaries: &["ffprobe"],
            ..archive
        };
        assert!(matches!(
            extract(&missing, &zip_path, &out),
            Err(MediaError::Archive(_))
        ));
    }

    #[test]
    fn extracts_tar_xz_binaries() {
        let dir = tempfile::tempdir().unwrap();
        let mut tar_bytes = Vec::new();
        {
            let mut b = tar::Builder::new(&mut tar_bytes);
            let data = b"probe-bytes";
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o755);
            h.set_cksum();
            b.append_data(&mut h, "pkg/bin/ffprobe", &data[..]).unwrap();
            b.finish().unwrap();
        }
        let mut xz = Vec::new();
        lzma_rs::xz_compress(&mut &tar_bytes[..], &mut xz).unwrap();
        let path = dir.path().join("a.tar.xz");
        std::fs::write(&path, xz).unwrap();
        let archive = PinnedArchive {
            url: "https://example.invalid/a.tar.xz",
            sha256: "",
            size: 0,
            kind: ArchiveKind::TarXz,
            binaries: &["ffprobe"],
        };
        let out = dir.path().join("bin");
        extract(&archive, &path, &out).unwrap();
        assert_eq!(std::fs::read(out.join("ffprobe")).unwrap(), b"probe-bytes");
    }
}
