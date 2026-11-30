//! Tauri commands for `crates/localai`: health check and model list of the local OpenAI-compatible server
//! (Ollama, LM Studio, llama.cpp) and Fanout's prompt helpers. Requests only go to the configured local
//! address; nothing is sent to a cloud service.

use fanout_localai::{
    CaptionRequest, Chapter, CommentClass, CommentInput, Health, Highlight, HighlightOptions, HighlightSegment, LocalAi, LocalAiConfig,
    LocalAiError, Platform, PlatformCaption, SegmentKeywords, TimedText,
};
use tauri::{AppHandle, State};

use crate::engine::EngineState;
use crate::error::{AppError, AppResult};

pub fn localai_error(err: LocalAiError) -> AppError {
    let code = match &err {
        LocalAiError::NotRunning { .. } => "local_ai_not_running",
        LocalAiError::ModelMissing(_) => "local_ai_model_missing",
        LocalAiError::BadOutput(_) => "local_ai_bad_output",
        LocalAiError::Timeout => "local_ai_timeout",
        LocalAiError::Http { .. } => "local_ai_error",
        LocalAiError::InvalidUrl(_) => "invalid_url",
        LocalAiError::RemoteNotAllowed(_) => "local_ai_remote_not_allowed",
        LocalAiError::InvalidInput(_) => "invalid_input",
    };
    AppError::new(code, err.to_string()).with_detail(format!("{err:?}"))
}

/// Client for the saved settings, or for `config` (the settings form tests an address before saving).
fn client(app: &AppHandle, state: &EngineState, config: Option<LocalAiConfig>) -> AppResult<LocalAi> {
    let cfg = config.unwrap_or_else(|| state.settings(app).localai);
    LocalAi::new(cfg).map_err(localai_error)
}

#[tauri::command]
pub async fn localai_health(app: AppHandle, state: State<'_, EngineState>, config: Option<LocalAiConfig>) -> AppResult<Health> {
    client(&app, &state, config)?.health().await.map_err(localai_error)
}

#[tauri::command]
pub async fn localai_models(app: AppHandle, state: State<'_, EngineState>, config: Option<LocalAiConfig>) -> AppResult<Vec<String>> {
    client(&app, &state, config)?.list_models().await.map_err(localai_error)
}

#[tauri::command]
pub async fn localai_caption(app: AppHandle, state: State<'_, EngineState>, platform: Platform, request: CaptionRequest) -> AppResult<PlatformCaption> {
    client(&app, &state, None)?.caption(platform, &request).await.map_err(localai_error)
}

#[tauri::command]
pub async fn localai_title_variants(
    app: AppHandle,
    state: State<'_, EngineState>,
    platform: Platform,
    content: String,
    count: Option<usize>,
    brand_voice: Option<String>,
) -> AppResult<Vec<String>> {
    client(&app, &state, None)?.title_variants(platform, &content, count.unwrap_or(5), brand_voice.as_deref()).await.map_err(localai_error)
}

#[tauri::command]
pub async fn localai_chapters(app: AppHandle, state: State<'_, EngineState>, segments: Vec<TimedText>) -> AppResult<Vec<Chapter>> {
    client(&app, &state, None)?.chapters(&segments).await.map_err(localai_error)
}

#[tauri::command]
pub async fn localai_classify_comments(app: AppHandle, state: State<'_, EngineState>, comments: Vec<CommentInput>) -> AppResult<Vec<CommentClass>> {
    client(&app, &state, None)?.classify_comments(&comments).await.map_err(localai_error)
}

#[tauri::command]
pub async fn localai_highlights(
    app: AppHandle,
    state: State<'_, EngineState>,
    segments: Vec<HighlightSegment>,
    options: Option<HighlightOptions>,
) -> AppResult<Vec<Highlight>> {
    client(&app, &state, None)?.highlights(&segments, &options.unwrap_or_default()).await.map_err(localai_error)
}

#[tauri::command]
pub async fn localai_broll_keywords(app: AppHandle, state: State<'_, EngineState>, segments: Vec<TimedText>) -> AppResult<Vec<SegmentKeywords>> {
    client(&app, &state, None)?.broll_keywords(&segments).await.map_err(localai_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_keep_the_german_message() {
        let e = localai_error(LocalAiError::NotRunning { url: "http://127.0.0.1:11434/v1".into(), detail: "refused".into() });
        assert_eq!(e.code, "local_ai_not_running");
        assert!(e.message.starts_with("Lokale KI nicht gefunden"));
        assert_eq!(localai_error(LocalAiError::Timeout).code, "local_ai_timeout");
    }
}
