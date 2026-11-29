//! whisper.cpp inference.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::transcript::{RawToken, Segment, Transcript, merge_tokens};
use crate::{Result, TranscribeError};

/// Sample rate whisper expects.
pub const SAMPLE_RATE: u32 = 16_000;

/// Cooperative cancellation flag shared between the UI thread and a running job.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Spoken language: detect automatically or force one (ISO 639-1, e.g. `de`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Auto,
    Code(String),
}

impl Default for Language {
    /// German, the main audience of Fanout.
    fn default() -> Self {
        Language::Code("de".into())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TranscribeOptions {
    pub language: Language,
    /// Translate to English instead of transcribing (whisper feature). Default off.
    pub translate: bool,
    /// CPU threads; 0 = number of logical cores (capped at 8).
    pub threads: u32,
    /// Optional context prompt (names, product terms) to improve spelling.
    pub initial_prompt: Option<String>,
    /// Beam search width; 0 or 1 = greedy (faster).
    pub beam_size: u32,
}

/// Progress callback: percent 0..=100.
pub type ProgressFn = Box<dyn FnMut(u8) + Send + 'static>;

/// A loaded model. Loading is expensive (hundreds of MB); keep one around and reuse it.
/// `Transcriber` is `Send + Sync`; each [`Transcriber::transcribe`] call creates its own decoder state.
pub struct Transcriber {
    ctx: WhisperContext,
    model_path: PathBuf,
}

impl Transcriber {
    /// Loads a ggml model file. GPU is used only when a GPU feature of this crate is enabled.
    pub fn load(model_path: &Path) -> Result<Self> {
        whisper_rs::install_logging_hooks();
        if !model_path.is_file() {
            return Err(TranscribeError::ModelMissing(
                model_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ));
        }
        let mut cp = WhisperContextParameters::default();
        if let Some(preset) = dtw_preset(model_path) {
            cp.dtw_parameters(whisper_rs::DtwParameters {
                mode: whisper_rs::DtwMode::ModelPreset {
                    model_preset: preset,
                },
                ..Default::default()
            });
        }
        let ctx = WhisperContext::new_with_params(model_path, cp).map_err(|e| {
            TranscribeError::ModelLoad {
                path: model_path.to_path_buf(),
                detail: e.to_string(),
            }
        })?;
        Ok(Self {
            ctx,
            model_path: model_path.to_path_buf(),
        })
    }

    pub fn model_path(&self) -> &Path {
        &self.model_path
    }

    /// Transcribes 16 kHz mono f32 PCM (`-1.0..=1.0`). Blocking and CPU heavy: call it from a blocking
    /// thread (see [`transcribe_blocking`]).
    pub fn transcribe(
        &self,
        pcm: &[f32],
        opts: &TranscribeOptions,
        progress: Option<ProgressFn>,
        cancel: Option<CancelToken>,
    ) -> Result<Transcript> {
        if pcm.is_empty() {
            return Err(TranscribeError::NoAudio);
        }
        if cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
            return Err(TranscribeError::Cancelled);
        }

        let strategy = if opts.beam_size > 1 {
            SamplingStrategy::BeamSearch {
                beam_size: opts.beam_size as i32,
                patience: -1.0,
            }
        } else {
            SamplingStrategy::Greedy { best_of: 1 }
        };
        let lang = match &opts.language {
            Language::Auto => "auto".to_string(),
            Language::Code(c) => c.to_ascii_lowercase(),
        };
        let mut params = FullParams::new(strategy);
        params.set_language(Some(&lang));
        params.set_translate(opts.translate);
        params.set_n_threads(effective_threads(opts.threads));
        params.set_token_timestamps(true);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_special(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);
        if let Some(p) = opts
            .initial_prompt
            .as_deref()
            .filter(|p| !p.trim().is_empty())
        {
            params.set_initial_prompt(p);
        }
        if let Some(mut cb) = progress {
            params.set_progress_callback_safe(move |p: i32| cb(p.clamp(0, 100) as u8));
        }
        if let Some(c) = cancel.clone() {
            params.set_abort_callback_safe(move || c.is_cancelled());
        }

        let mut state = self.ctx.create_state()?;
        let run = state.full(params, pcm);
        if cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
            return Err(TranscribeError::Cancelled);
        }
        run?;

        let language = whisper_rs::get_lang_str(state.full_lang_id_from_state())
            .map(str::to_string)
            .unwrap_or(lang);
        let eot = self.ctx.token_eot();
        let mut segments = Vec::new();
        for seg in state.as_iter() {
            let start_ms = cs_to_ms(seg.start_timestamp());
            let end_ms = cs_to_ms(seg.end_timestamp()).max(start_ms);
            let text = seg
                .to_str_lossy()
                .map(|t| t.trim().to_string())
                .unwrap_or_default();
            if crate::transcript::is_non_speech(&text) {
                continue;
            }
            let mut tokens = Vec::with_capacity(seg.n_tokens().max(0) as usize);
            for i in 0..seg.n_tokens() {
                let Some(tok) = seg.get_token(i) else {
                    continue;
                };
                // Special tokens (timestamps, <|endoftext|>, language tags) are >= eot.
                if tok.token_id() >= eot {
                    continue;
                }
                let data = tok.token_data();
                let bytes = tok.to_bytes().map(<[u8]>::to_vec).unwrap_or_default();
                tokens.push(RawToken {
                    bytes,
                    start_ms: cs_to_ms(data.t0),
                    end_ms: cs_to_ms(data.t1),
                    prob: data.p,
                    // -1 when the model was loaded without alignment heads.
                    dtw_ms: (data.t_dtw >= 0).then(|| cs_to_ms(data.t_dtw)),
                });
            }
            let words = merge_tokens(&tokens, start_ms, end_ms);
            if text.is_empty() && words.is_empty() {
                continue;
            }
            // With DTW word times the segment follows its words (whisper's segment ends often run into the
            // following pause, so the subtitle would stay on screen over silence).
            let (start_ms, end_ms) =
                if tokens.iter().all(|t| t.dtw_ms.is_some()) && !words.is_empty() {
                    (
                        words[0].start_ms,
                        words.iter().map(|w| w.end_ms).max().unwrap_or(end_ms),
                    )
                } else {
                    (start_ms, end_ms)
                };
            segments.push(Segment {
                start_ms,
                end_ms,
                text,
                words,
            });
        }
        Ok(Transcript { language, segments })
    }
}

/// DTW alignment heads for the model file (by its ggml file name); `None` = unknown model, no DTW.
fn dtw_preset(model_path: &Path) -> Option<whisper_rs::DtwModelPreset> {
    use whisper_rs::DtwModelPreset as P;
    let name = model_path
        .file_name()?
        .to_string_lossy()
        .to_ascii_lowercase();
    let stem = name.strip_prefix("ggml-")?.strip_suffix(".bin")?;
    // Quantised files (ggml-small-q5_1.bin) use the same heads.
    let base = stem.split("-q").next().unwrap_or(stem);
    Some(match base {
        "tiny" => P::Tiny,
        "tiny.en" => P::TinyEn,
        "base" => P::Base,
        "base.en" => P::BaseEn,
        "small" => P::Small,
        "small.en" => P::SmallEn,
        "medium" => P::Medium,
        "medium.en" => P::MediumEn,
        "large-v1" => P::LargeV1,
        "large-v2" => P::LargeV2,
        "large-v3" | "large" => P::LargeV3,
        "large-v3-turbo" => P::LargeV3Turbo,
        _ => return None,
    })
}

fn cs_to_ms(cs: i64) -> u64 {
    (cs.max(0) as u64) * 10
}

fn effective_threads(requested: u32) -> i32 {
    if requested > 0 {
        return requested as i32;
    }
    std::thread::available_parallelism()
        .map(|n| n.get().min(8) as i32)
        .unwrap_or(4)
}

/// Runs [`Transcriber::transcribe`] on tokio's blocking pool.
pub async fn transcribe_blocking(
    transcriber: Arc<Transcriber>,
    pcm: Vec<f32>,
    opts: TranscribeOptions,
    progress: Option<ProgressFn>,
    cancel: Option<CancelToken>,
) -> Result<Transcript> {
    tokio::task::spawn_blocking(move || transcriber.transcribe(&pcm, &opts, progress, cancel))
        .await
        .map_err(|e| TranscribeError::Whisper(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dtw_preset_from_model_file_name() {
        let p = |n: &str| dtw_preset(Path::new(n)).map(|p| format!("{p:?}"));
        assert_eq!(p("/m/ggml-base.bin").as_deref(), Some("Base"));
        assert_eq!(p("ggml-small.bin").as_deref(), Some("Small"));
        assert_eq!(p("ggml-small-q5_1.bin").as_deref(), Some("Small"));
        assert_eq!(
            p("ggml-large-v3-turbo.bin").as_deref(),
            Some("LargeV3Turbo")
        );
        assert_eq!(p("ggml-medium.en.bin").as_deref(), Some("MediumEn"));
        assert_eq!(p("custom-model.bin"), None);
    }
}
