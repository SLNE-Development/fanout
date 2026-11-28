//! Client for a **local** OpenAI-compatible LLM endpoint (Ollama, LM Studio, llama.cpp server) plus
//! Fanout's prompt helpers (captions, titles, chapters, comment sentiment, highlights, B-roll keywords).
//!
//! Privacy: requests only ever go to the configured base URL. Non-loopback hosts are rejected unless
//! [`LocalAiConfig::allow_remote`] is set, redirects are never followed and system proxies are ignored.

mod client;
mod error;
pub mod json;
pub mod prompts;

pub use client::{
    ChatOptions, DEFAULT_BASE_URL, DEFAULT_MODEL, Health, LocalAi, LocalAiConfig, Message, Role,
    parse_json, validate_base_url,
};
pub use error::{LocalAiError, Result};
pub use prompts::{
    CaptionRequest, Chapter, ChapterIssue, CommentClass, CommentInput, Highlight, HighlightOptions,
    HighlightSegment, Platform, PlatformCaption, PlatformLimits, SegmentKeywords, Sentiment,
    TimedText, format_chapters, normalize_chapters, validate_chapters,
};
