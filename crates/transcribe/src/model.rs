//! Whisper model catalogue and on-demand download with pinned SHA-256.

use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{CancelToken, Result, TranscribeError};

/// Hugging Face revision of `ggerganov/whisper.cpp` the hashes below were taken from.
/// Downloads use this commit (not `main`) so the files can never change under us.
pub const HF_REVISION: &str = "5359861c739e955e79d9a303bcbc70fb988958b1";
const HF_BASE: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve";

/// A known whisper.cpp model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WhisperModel {
    Base,
    Small,
    Medium,
    LargeV3Turbo,
}

/// Static facts about a model for the model picker.
#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    pub model: WhisperModel,
    /// Stable id (`base`, `small`, `medium`, `large-v3-turbo`).
    pub id: &'static str,
    /// German display name.
    pub label: &'static str,
    /// German one-line hint (speed / quality trade-off).
    pub hint: &'static str,
    pub file_name: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    pub url: String,
}

impl WhisperModel {
    pub const ALL: [WhisperModel; 4] = [
        WhisperModel::Base,
        WhisperModel::Small,
        WhisperModel::Medium,
        WhisperModel::LargeV3Turbo,
    ];

    pub fn id(self) -> &'static str {
        match self {
            WhisperModel::Base => "base",
            WhisperModel::Small => "small",
            WhisperModel::Medium => "medium",
            WhisperModel::LargeV3Turbo => "large-v3-turbo",
        }
    }

    pub fn from_id(id: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|m| m.id() == id)
            .ok_or_else(|| TranscribeError::UnknownModel(id.to_string()))
    }

    pub fn file_name(self) -> &'static str {
        match self {
            WhisperModel::Base => "ggml-base.bin",
            WhisperModel::Small => "ggml-small.bin",
            WhisperModel::Medium => "ggml-medium.bin",
            WhisperModel::LargeV3Turbo => "ggml-large-v3-turbo.bin",
        }
    }

    pub fn size_bytes(self) -> u64 {
        match self {
            WhisperModel::Base => 147_951_465,
            WhisperModel::Small => 487_601_967,
            WhisperModel::Medium => 1_533_763_059,
            WhisperModel::LargeV3Turbo => 1_624_555_275,
        }
    }

    pub fn sha256(self) -> &'static str {
        match self {
            WhisperModel::Base => {
                "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe"
            }
            WhisperModel::Small => {
                "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b"
            }
            WhisperModel::Medium => {
                "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208"
            }
            WhisperModel::LargeV3Turbo => {
                "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69"
            }
        }
    }

    pub fn url(self) -> String {
        format!("{HF_BASE}/{HF_REVISION}/{}", self.file_name())
    }

    pub fn info(self) -> ModelInfo {
        let (label, hint) = match self {
            WhisperModel::Base => ("Basis", "Schnell, für klare Sprache ausreichend"),
            WhisperModel::Small => ("Klein", "Guter Kompromiss aus Tempo und Genauigkeit"),
            WhisperModel::Medium => ("Mittel", "Genauer, braucht deutlich länger"),
            WhisperModel::LargeV3Turbo => (
                "Groß (Turbo)",
                "Beste Qualität, schnell auf starken Rechnern",
            ),
        };
        ModelInfo {
            model: self,
            id: self.id(),
            label,
            hint,
            file_name: self.file_name(),
            size_bytes: self.size_bytes(),
            sha256: self.sha256(),
            url: self.url(),
        }
    }

    /// Where the model lives inside `models_dir`.
    pub fn path_in(self, models_dir: &Path) -> PathBuf {
        models_dir.join(self.file_name())
    }

    /// Cheap check (existence + exact size). Use [`verify_model`] for a full hash check.
    pub fn is_downloaded(self, models_dir: &Path) -> bool {
        std::fs::metadata(self.path_in(models_dir))
            .map(|m| m.is_file() && m.len() == self.size_bytes())
            .unwrap_or(false)
    }
}

/// Catalogue entry plus local state.
#[derive(Debug, Clone, Serialize)]
pub struct ModelStatus {
    #[serde(flatten)]
    pub info: ModelInfo,
    pub downloaded: bool,
    pub path: PathBuf,
}

/// All known models and whether they are present in `models_dir`.
pub fn list_models(models_dir: &Path) -> Vec<ModelStatus> {
    WhisperModel::ALL
        .into_iter()
        .map(|m| ModelStatus {
            info: m.info(),
            downloaded: m.is_downloaded(models_dir),
            path: m.path_in(models_dir),
        })
        .collect()
}

/// Download progress: bytes on disk so far and the total size.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct DownloadProgress {
    pub downloaded: u64,
    pub total: u64,
}

/// Downloads `model` into `models_dir` (created if needed) and returns the final path.
///
/// * Already present with correct size → returns immediately (no network).
/// * Data goes to `<file>.part`; an interrupted download resumes with an HTTP `Range` request.
/// * The SHA-256 is verified before the file is renamed into place; a mismatch deletes the part file.
/// * `progress` is called at most every ~256 KiB; `cancel` is checked per chunk (the part file is kept so
///   a later call resumes).
pub async fn download_model(
    model: WhisperModel,
    models_dir: &Path,
    mut progress: impl FnMut(DownloadProgress) + Send,
    cancel: Option<&CancelToken>,
) -> Result<PathBuf> {
    download_file(
        &model.url(),
        &model.path_in(models_dir),
        model.size_bytes(),
        model.sha256(),
        &mut progress,
        cancel,
    )
    .await
}

async fn download_file(
    url: &str,
    target: &Path,
    total: u64,
    sha256: &str,
    progress: &mut (dyn FnMut(DownloadProgress) + Send),
    cancel: Option<&CancelToken>,
) -> Result<PathBuf> {
    if std::fs::metadata(target)
        .map(|m| m.len() == total)
        .unwrap_or(false)
    {
        progress(DownloadProgress {
            downloaded: total,
            total,
        });
        return Ok(target.to_path_buf());
    }
    if let Some(dir) = target.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let part = part_path(target);

    let mut have = tokio::fs::metadata(&part)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if have > total {
        tokio::fs::remove_file(&part).await?;
        have = 0;
    }

    // Hash what we already have so resuming does not need a second full pass.
    let mut hasher = Sha256::new();
    if have > 0 {
        let mut f = tokio::fs::File::open(&part).await?;
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = f.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
    }

    if have < total {
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|e| TranscribeError::Download(e.to_string()))?;
        let mut req = client.get(url);
        if have > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
        }
        let resp = req
            .send()
            .await
            .map_err(|e| TranscribeError::Download(e.to_string()))?;
        let status = resp.status();
        let mut file = if have > 0 && status == reqwest::StatusCode::PARTIAL_CONTENT {
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(&part)
                .await?
        } else if status.is_success() {
            // Server ignored the range (200): start over.
            have = 0;
            hasher = Sha256::new();
            tokio::fs::File::create(&part).await?
        } else {
            return Err(TranscribeError::Download(format!("HTTP {status}")));
        };

        let mut stream = resp.bytes_stream();
        let mut last_report = 0u64;
        progress(DownloadProgress {
            downloaded: have,
            total,
        });
        while let Some(chunk) = stream.next().await {
            if cancel.is_some_and(|c| c.is_cancelled()) {
                file.flush().await?;
                return Err(TranscribeError::Cancelled);
            }
            let chunk = chunk.map_err(|e| TranscribeError::Download(e.to_string()))?;
            file.write_all(&chunk).await?;
            hasher.update(&chunk);
            have += chunk.len() as u64;
            if have - last_report >= 256 * 1024 || have == total {
                last_report = have;
                progress(DownloadProgress {
                    downloaded: have,
                    total,
                });
            }
        }
        file.flush().await?;
        drop(file);
    }

    let actual = hex::encode(hasher.finalize());
    if have != total || !actual.eq_ignore_ascii_case(sha256) {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(TranscribeError::ChecksumMismatch {
            expected: sha256.to_string(),
            actual,
        });
    }
    tokio::fs::rename(&part, target).await?;
    progress(DownloadProgress {
        downloaded: total,
        total,
    });
    Ok(target.to_path_buf())
}

fn part_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    target.with_file_name(name)
}

/// Full SHA-256 check of an installed model (slow for large models; run on a blocking thread).
pub fn verify_model(model: WhisperModel, models_dir: &Path) -> Result<bool> {
    use std::io::Read;
    let path = model.path_in(models_dir);
    let mut f = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()).eq_ignore_ascii_case(model.sha256()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_is_consistent() {
        for m in WhisperModel::ALL {
            assert_eq!(WhisperModel::from_id(m.id()).unwrap(), m);
            assert_eq!(m.sha256().len(), 64);
            assert!(m.url().contains(HF_REVISION));
            assert!(m.url().ends_with(m.file_name()));
        }
        assert!(WhisperModel::from_id("tiny").is_err());
    }

    #[test]
    fn serde_ids_match() {
        let json = serde_json::to_string(&WhisperModel::LargeV3Turbo).unwrap();
        assert_eq!(json, "\"large-v3-turbo\"");
    }

    #[test]
    fn list_reports_missing_models() {
        let dir = std::env::temp_dir().join("fanout-transcribe-empty-models");
        let list = list_models(&dir);
        assert_eq!(list.len(), 4);
        assert!(list.iter().all(|m| !m.downloaded));
    }

    #[tokio::test]
    async fn download_hash_mismatch_removes_part() {
        // A tiny "download" served from an existing part file: total already reached, so no network.
        let dir = std::env::temp_dir().join(format!("fanout-dl-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("x.bin");
        std::fs::write(part_path(&target), b"hello").unwrap();
        let err = download_file(
            "http://127.0.0.1:9/never",
            &target,
            5,
            &"0".repeat(64),
            &mut |_| {},
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, TranscribeError::ChecksumMismatch { .. }));
        assert!(!part_path(&target).exists());

        // Correct hash of "hello" → renamed into place.
        std::fs::write(part_path(&target), b"hello").unwrap();
        let ok = download_file(
            "http://127.0.0.1:9/never",
            &target,
            5,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
            &mut |_| {},
            None,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(ok).unwrap(), b"hello");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
