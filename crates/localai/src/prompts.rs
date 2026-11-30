//! Prompt helpers for Fanout features. Every helper validates and normalises the model output so the
//! caller gets data that is safe to show/publish (length limits, ascending chapters, clip ranges).

use std::collections::HashSet;

use serde::{Deserialize, Deserializer, Serialize};

use crate::{LocalAi, LocalAiError, Result};

/// Characters of transcript passed to the model at most (keeps small local models within context).
pub const MAX_INPUT_CHARS: usize = 12_000;
const RETRIES: u32 = 2;

fn language_name(code: &str) -> String {
    match code.to_ascii_lowercase().as_str() {
        "de" => "Deutsch".into(),
        "en" => "Englisch".into(),
        "fr" => "Französisch".into(),
        "es" => "Spanisch".into(),
        "it" => "Italienisch".into(),
        "nl" => "Niederländisch".into(),
        "pl" => "Polnisch".into(),
        "tr" => "Türkisch".into(),
        other => other.to_string(),
    }
}

/// Truncates at a character boundary, preferring a word boundary, without adding an ellipsis.
pub fn truncate_chars(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    match cut.rfind(char::is_whitespace) {
        Some(pos) if pos > cut.len() * 2 / 3 => cut[..pos].trim_end().to_string(),
        _ => cut.trim_end().to_string(),
    }
}

fn clip_input(s: &str) -> String {
    truncate_chars(s, MAX_INPUT_CHARS)
}

/// `mm:ss` or `h:mm:ss`.
pub fn format_timestamp(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// Parses `ss`, `mm:ss`, `hh:mm:ss` (optionally with `.fff`) or a JSON number of seconds.
pub fn parse_timestamp(v: &serde_json::Value) -> Option<u64> {
    match v {
        serde_json::Value::Number(n) => n
            .as_f64()
            .filter(|f| *f >= 0.0)
            .map(|f| (f * 1000.0) as u64),
        serde_json::Value::String(s) => {
            let s = s.trim().trim_start_matches('[').trim_end_matches(']');
            let parts: Vec<&str> = s.split(':').collect();
            if parts.is_empty() || parts.len() > 3 {
                return None;
            }
            let mut total = 0f64;
            for (i, p) in parts.iter().enumerate() {
                let v: f64 = p.trim().parse().ok()?;
                if v < 0.0 || (i > 0 && v >= 60.0) {
                    return None;
                }
                total = total * 60.0 + v;
            }
            Some((total * 1000.0).round() as u64)
        }
        _ => None,
    }
}

/// A span of transcript text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimedText {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

fn transcript_lines(segments: &[TimedText]) -> String {
    let mut out = String::new();
    for s in segments {
        let line = format!("[{}] {}\n", format_timestamp(s.start_ms), s.text.trim());
        if out.len() + line.len() > MAX_INPUT_CHARS {
            break;
        }
        out.push_str(&line);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Captions
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Youtube,
    Tiktok,
    Instagram,
}

/// Platform text limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PlatformLimits {
    pub title_max: Option<usize>,
    /// Maximum length of the caption/description including hashtags.
    pub text_max: usize,
    pub hashtags_max: usize,
    pub hashtags_default: usize,
}

impl Platform {
    pub fn limits(self) -> PlatformLimits {
        match self {
            Platform::Youtube => PlatformLimits {
                title_max: Some(100),
                text_max: 5000,
                hashtags_max: 15,
                hashtags_default: 3,
            },
            Platform::Tiktok => PlatformLimits {
                title_max: None,
                text_max: 2200,
                hashtags_max: 10,
                hashtags_default: 5,
            },
            Platform::Instagram => PlatformLimits {
                title_max: None,
                text_max: 2200,
                hashtags_max: 30,
                hashtags_default: 5,
            },
        }
    }

    fn guidance(self) -> &'static str {
        match self {
            Platform::Youtube => {
                "YouTube: ein Titel (max. 70 Zeichen ideal, nie über 100) mit Neugier-Effekt ohne Clickbait-Lügen, \
                 und eine Beschreibung: die ersten zwei Sätze fassen den Mehrwert zusammen, danach kurze Absätze."
            }
            Platform::Tiktok => {
                "TikTok: eine kurze, lockere Caption (1–3 Sätze, max. 150 Zeichen ideal) mit einem Hook am Anfang."
            }
            Platform::Instagram => {
                "Instagram: eine Caption mit starkem ersten Satz (vor dem „mehr“), danach 2–4 kurze Absätze und \
                 eine Handlungsaufforderung am Ende. Emojis sparsam."
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptionRequest {
    /// Transcript, summary or notes describing the video.
    pub content: String,
    /// Optional working title / topic.
    pub topic: Option<String>,
    /// Tone of voice of the creator, provided by the user.
    pub brand_voice: Option<String>,
    /// Number of hashtags; `None` = platform default.
    pub hashtags: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlatformCaption {
    pub platform: Platform,
    /// YouTube only.
    pub title: Option<String>,
    /// Caption/description without hashtags.
    pub text: String,
    /// Normalised `#tag` list.
    pub hashtags: Vec<String>,
}

impl PlatformCaption {
    /// Text ready to paste: caption + blank line + hashtags; respects the platform limit.
    pub fn full_text(&self) -> String {
        if self.hashtags.is_empty() {
            self.text.clone()
        } else {
            format!("{}\n\n{}", self.text, self.hashtags.join(" "))
        }
    }
}

/// `#Tag`, without spaces/punctuation, deduplicated case-insensitively.
pub fn normalize_hashtags(raw: &[String], max: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    raw.iter()
        .flat_map(|t| t.split_whitespace())
        .filter_map(|t| {
            let core: String = t
                .trim_start_matches('#')
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if core.is_empty() || core.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            seen.insert(core.to_lowercase()).then(|| format!("#{core}"))
        })
        .take(max)
        .collect()
}

/// Applies the platform rules to raw model output.
pub fn finalize_caption(
    platform: Platform,
    title: Option<String>,
    text: String,
    hashtags: Vec<String>,
    wanted_tags: usize,
) -> PlatformCaption {
    let limits = platform.limits();
    let clean = |s: &str| -> String {
        let s = if platform == Platform::Youtube {
            // YouTube rejects angle brackets in titles and descriptions.
            s.replace(['<', '>'], "")
        } else {
            s.to_string()
        };
        s.trim().to_string()
    };
    let hashtags = normalize_hashtags(&hashtags, wanted_tags.min(limits.hashtags_max));
    // Hashtags inside the text count against the platform maximum too; strip trailing tag blocks the
    // model might have added anyway.
    let mut text = clean(&text);
    while let Some(last) = text.lines().last() {
        let words: Vec<&str> = last.split_whitespace().collect();
        if !words.is_empty() && words.iter().all(|w| w.starts_with('#')) {
            let cut = text.len() - last.len();
            text.truncate(cut);
            text = text.trim_end().to_string();
        } else {
            break;
        }
    }
    let tags_len = if hashtags.is_empty() {
        0
    } else {
        2 + hashtags.join(" ").chars().count()
    };
    let text = truncate_chars(&text, limits.text_max.saturating_sub(tags_len));
    let title = match limits.title_max {
        Some(max) => title
            .map(|t| truncate_chars(&clean(t.trim_matches('"')), max))
            .filter(|t| !t.is_empty()),
        None => None,
    };
    PlatformCaption {
        platform,
        title,
        text,
        hashtags,
    }
}

// ---------------------------------------------------------------------------------------------
// Chapters
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chapter {
    pub start_ms: u64,
    pub title: String,
}

/// YouTube's rules: first chapter at 0:00, at least 3 chapters, each at least 10 s long, ascending.
pub const MIN_CHAPTER_MS: u64 = 10_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ChapterIssue {
    TooFew,
    FirstNotZero,
    NotAscending,
    TooShort { index: usize },
    BeyondEnd { index: usize },
    EmptyTitle { index: usize },
}

/// Checks a chapter list against YouTube's rules.
pub fn validate_chapters(
    chapters: &[Chapter],
    duration_ms: u64,
) -> std::result::Result<(), ChapterIssue> {
    if chapters.len() < 3 {
        return Err(ChapterIssue::TooFew);
    }
    if chapters[0].start_ms != 0 {
        return Err(ChapterIssue::FirstNotZero);
    }
    for (i, c) in chapters.iter().enumerate() {
        if c.title.trim().is_empty() {
            return Err(ChapterIssue::EmptyTitle { index: i });
        }
        if c.start_ms >= duration_ms {
            return Err(ChapterIssue::BeyondEnd { index: i });
        }
        let end = chapters
            .get(i + 1)
            .map(|n| n.start_ms)
            .unwrap_or(duration_ms);
        if end < c.start_ms {
            return Err(ChapterIssue::NotAscending);
        }
        if end - c.start_ms < MIN_CHAPTER_MS {
            return Err(ChapterIssue::TooShort { index: i });
        }
    }
    Ok(())
}

/// Turns raw `(start, title)` pairs into a valid list where possible: sorts, rounds to whole seconds,
/// forces the first to 0:00, drops entries past the end, too close to the previous one or untitled.
pub fn normalize_chapters(raw: Vec<(u64, String)>, duration_ms: u64) -> Vec<Chapter> {
    let mut raw: Vec<(u64, String)> = raw
        .into_iter()
        .map(|(ms, t)| {
            (
                ms / 1000 * 1000,
                truncate_chars(t.trim().trim_matches('"'), 100),
            )
        })
        .filter(|(ms, t)| !t.is_empty() && *ms < duration_ms)
        .collect();
    raw.sort_by_key(|(ms, _)| *ms);
    let mut out: Vec<Chapter> = Vec::new();
    for (i, (ms, title)) in raw.into_iter().enumerate() {
        let start = if i == 0 { 0 } else { ms };
        if let Some(prev) = out.last()
            && start < prev.start_ms + MIN_CHAPTER_MS
        {
            continue;
        }
        out.push(Chapter {
            start_ms: start,
            title,
        });
    }
    // The last chapter must also last 10 s.
    while out.len() > 1 && duration_ms.saturating_sub(out.last().unwrap().start_ms) < MIN_CHAPTER_MS
    {
        out.pop();
    }
    out
}

/// `00:00 Intro` lines for the YouTube description.
pub fn format_chapters(chapters: &[Chapter]) -> String {
    let long = chapters.iter().any(|c| c.start_ms >= 3_600_000);
    chapters
        .iter()
        .map(|c| {
            let ts = if long {
                let s = c.start_ms / 1000;
                format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
            } else {
                format_timestamp(c.start_ms)
            };
            format!("{ts} {}", c.title)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ---------------------------------------------------------------------------------------------
// Comment sentiment
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sentiment {
    Positive,
    Neutral,
    Negative,
    Question,
    Spam,
}

impl Sentiment {
    /// Lenient parsing (English or German labels).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "positive" | "positiv" | "pos" => Some(Self::Positive),
            "neutral" => Some(Self::Neutral),
            "negative" | "negativ" | "neg" => Some(Self::Negative),
            "question" | "frage" => Some(Self::Question),
            "spam" | "werbung" => Some(Self::Spam),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for Sentiment {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(Sentiment::parse(&s).unwrap_or(Sentiment::Neutral))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommentInput {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommentClass {
    pub id: String,
    pub sentiment: Sentiment,
}

#[derive(Deserialize)]
struct RawClass {
    n: usize,
    label: Sentiment,
}

#[derive(Deserialize)]
struct RawClasses {
    results: Vec<RawClass>,
}

/// Maps 1-based numbered model results back to comment ids; anything missing is `Neutral`.
fn map_classes(batch: &[CommentInput], raw: Vec<RawClass>) -> Vec<CommentClass> {
    let mut labels = vec![Sentiment::Neutral; batch.len()];
    for r in raw {
        if (1..=batch.len()).contains(&r.n) {
            labels[r.n - 1] = r.label;
        }
    }
    batch
        .iter()
        .zip(labels)
        .map(|(c, sentiment)| CommentClass {
            id: c.id.clone(),
            sentiment,
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Highlights (long → shorts)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HighlightSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// Audio/visual energy 0..1 from the media analysis.
    pub energy: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HighlightOptions {
    pub count: usize,
    pub min_ms: u64,
    pub max_ms: u64,
}

impl Default for HighlightOptions {
    fn default() -> Self {
        Self {
            count: 5,
            min_ms: 15_000,
            max_ms: 60_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Highlight {
    pub start_ms: u64,
    pub end_ms: u64,
    /// 0..100, higher is better.
    pub score: f32,
    /// Hook text for the first seconds / overlay.
    pub hook: String,
    /// Why this clip works (German, shown in the UI).
    pub reason: String,
}

/// Raw clip suggestion as returned by the model (segment indices are 0-based).
#[derive(Debug, Clone, Deserialize)]
pub struct RawClip {
    #[serde(alias = "start")]
    pub start_segment: usize,
    #[serde(alias = "end")]
    pub end_segment: usize,
    #[serde(default)]
    pub score: f32,
    #[serde(default)]
    pub hook: String,
    #[serde(default)]
    pub reason: String,
}

/// Snaps clips to segment boundaries, enforces `min_ms..=max_ms`, removes overlaps (better score wins),
/// sorts by score (ties: higher mean energy) and keeps `count`.
pub fn normalize_clips(
    raw: Vec<RawClip>,
    segments: &[HighlightSegment],
    opts: &HighlightOptions,
) -> Vec<Highlight> {
    let n = segments.len();
    if n == 0 {
        return Vec::new();
    }
    let mut clips: Vec<(Highlight, f32)> = Vec::new();
    for r in raw {
        let (mut a, mut b) = (r.start_segment.min(n - 1), r.end_segment.min(n - 1));
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        let dur = |a: usize, b: usize| segments[b].end_ms.saturating_sub(segments[a].start_ms);
        // Too short: grow forwards, then backwards.
        while dur(a, b) < opts.min_ms && (b + 1 < n || a > 0) {
            if b + 1 < n {
                b += 1;
            } else {
                a -= 1;
            }
        }
        // Too long: shrink from the end (keep the hook at the start).
        while dur(a, b) > opts.max_ms && b > a {
            b -= 1;
        }
        let start = segments[a].start_ms;
        let mut end = segments[b].end_ms;
        if end - start > opts.max_ms {
            end = start + opts.max_ms;
        }
        if end - start < opts.min_ms {
            continue; // whole video shorter than a clip
        }
        let energy = segments[a..=b].iter().map(|s| s.energy).sum::<f32>() / (b - a + 1) as f32;
        clips.push((
            Highlight {
                start_ms: start,
                end_ms: end,
                score: r.score.clamp(0.0, 100.0),
                hook: truncate_chars(&r.hook, 120),
                reason: truncate_chars(&r.reason, 300),
            },
            energy,
        ));
    }
    clips.sort_by(|x, y| y.0.score.total_cmp(&x.0.score).then(y.1.total_cmp(&x.1)));
    let mut out: Vec<Highlight> = Vec::new();
    for (c, _) in clips {
        if out
            .iter()
            .any(|o| c.start_ms < o.end_ms && o.start_ms < c.end_ms)
        {
            continue;
        }
        out.push(c);
        if out.len() >= opts.count {
            break;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// B-roll keywords
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SegmentKeywords {
    pub index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub keywords: Vec<String>,
}

// ---------------------------------------------------------------------------------------------
// Client methods
// ---------------------------------------------------------------------------------------------

impl LocalAi {
    fn lang(&self) -> String {
        language_name(&self.config().output_language)
    }

    fn voice(brand_voice: Option<&str>) -> String {
        match brand_voice.map(str::trim).filter(|v| !v.is_empty()) {
            Some(v) => {
                format!("\nMarkenstimme / Tonalität des Creators (unbedingt einhalten):\n{v}\n")
            }
            None => String::new(),
        }
    }

    /// Caption (and YouTube title/description) for one platform.
    pub async fn caption(
        &self,
        platform: Platform,
        req: &CaptionRequest,
    ) -> Result<PlatformCaption> {
        if req.content.trim().is_empty() && req.topic.as_deref().unwrap_or("").trim().is_empty() {
            return Err(LocalAiError::InvalidInput("Kein Inhalt angegeben.".into()));
        }
        let limits = platform.limits();
        let tags = req
            .hashtags
            .unwrap_or(limits.hashtags_default)
            .min(limits.hashtags_max);
        #[derive(Deserialize)]
        struct Raw {
            #[serde(default)]
            title: Option<String>,
            #[serde(default, alias = "description", alias = "caption")]
            text: String,
            #[serde(default)]
            hashtags: Vec<String>,
        }
        let system = format!(
            "Du bist Social-Media-Redakteur:in. Schreibe auf {lang}. {guide}{voice}\
             Erfinde keine Fakten, die nicht im Inhalt stehen. Gib genau {tags} passende Hashtags zurück \
             (ohne Leerzeichen, nicht im Text wiederholen).",
            lang = self.lang(),
            guide = platform.guidance(),
            voice = Self::voice(req.brand_voice.as_deref()),
        );
        let schema = if platform == Platform::Youtube {
            r##"{"title": "string", "text": "Beschreibung", "hashtags": ["#tag"]}"##
        } else {
            r##"{"text": "Caption", "hashtags": ["#tag"]}"##
        };
        let user = format!(
            "{}Inhalt des Videos:\n{}",
            req.topic
                .as_deref()
                .map(|t| format!("Thema: {t}\n"))
                .unwrap_or_default(),
            clip_input(&req.content)
        );
        let raw: Raw = self.chat_json(&system, &user, schema, RETRIES).await?;
        if raw.text.trim().is_empty() {
            return Err(LocalAiError::BadOutput("empty caption".into()));
        }
        Ok(finalize_caption(
            platform,
            raw.title,
            raw.text,
            raw.hashtags,
            tags,
        ))
    }

    /// `n` distinct title variants for A/B tests.
    pub async fn title_variants(
        &self,
        platform: Platform,
        content: &str,
        n: usize,
        brand_voice: Option<&str>,
    ) -> Result<Vec<String>> {
        let n = n.clamp(2, 10);
        let max = platform.limits().title_max.unwrap_or(100);
        #[derive(Deserialize)]
        struct Raw {
            titles: Vec<String>,
        }
        let system = format!(
            "Du schreibst Titel für {p:?}-Videos auf {lang}. Erzeuge {n} deutlich unterschiedliche Varianten \
             (z. B. Frage, Zahl, Nutzenversprechen, Neugier), jeweils höchstens {max} Zeichen, kein Clickbait, \
             der Inhalt muss stimmen.{voice}",
            p = platform,
            lang = self.lang(),
            voice = Self::voice(brand_voice),
        );
        let raw: Raw = self
            .chat_json(
                &system,
                &clip_input(content),
                r#"{"titles": ["string"]}"#,
                RETRIES,
            )
            .await?;
        let mut seen = HashSet::new();
        let titles: Vec<String> = raw
            .titles
            .into_iter()
            .map(|t| truncate_chars(t.trim().trim_matches('"'), max))
            .filter(|t| !t.is_empty() && seen.insert(t.to_lowercase()))
            .take(n)
            .collect();
        if titles.is_empty() {
            return Err(LocalAiError::BadOutput("no titles".into()));
        }
        Ok(titles)
    }

    /// YouTube chapters from a timed transcript. The result is normalised (first at 0:00, ascending,
    /// ≥ 10 s apart); check [`validate_chapters`] before publishing (a short video may yield < 3).
    pub async fn chapters(&self, segments: &[TimedText]) -> Result<Vec<Chapter>> {
        let duration = segments.iter().map(|s| s.end_ms).max().unwrap_or(0);
        if duration < 3 * MIN_CHAPTER_MS {
            return Err(LocalAiError::InvalidInput(
                "Das Video ist zu kurz für Kapitel (mindestens 30 Sekunden).".into(),
            ));
        }
        #[derive(Deserialize)]
        struct RawChapter {
            start: serde_json::Value,
            title: String,
        }
        #[derive(Deserialize)]
        struct Raw {
            chapters: Vec<RawChapter>,
        }
        let wanted = (duration / 120_000).clamp(3, 15);
        let system = format!(
            "Du erstellst YouTube-Kapitel auf {lang}. Wähle etwa {wanted} Themenwechsel aus dem Transkript. \
             Das erste Kapitel beginnt bei 00:00. Zeitstempel nur aus dem Transkript übernehmen, aufsteigend, \
             mindestens 10 Sekunden Abstand. Titel kurz (2–6 Wörter), ohne Nummerierung.",
            lang = self.lang(),
        );
        let raw: Raw = self
            .chat_json(
                &system,
                &format!(
                    "Videolänge: {}\nTranskript:\n{}",
                    format_timestamp(duration),
                    transcript_lines(segments)
                ),
                r#"{"chapters": [{"start": "mm:ss", "title": "string"}]}"#,
                RETRIES,
            )
            .await?;
        let pairs = raw
            .chapters
            .into_iter()
            .filter_map(|c| parse_timestamp(&c.start).map(|ms| (ms, c.title)))
            .collect();
        let chapters = normalize_chapters(pairs, duration);
        if chapters.is_empty() {
            return Err(LocalAiError::BadOutput("no usable chapters".into()));
        }
        Ok(chapters)
    }

    /// Classifies comments (batched by 25).
    pub async fn classify_comments(&self, comments: &[CommentInput]) -> Result<Vec<CommentClass>> {
        let system = "Ordne jeden Kommentar genau einer Kategorie zu: positive, neutral, negative, \
                      question (der Kommentar stellt eine Frage an den Creator) oder spam (Werbung, Links, Bots, \
                      Betrug). Kritik ohne Beleidigung ist negative, nicht spam.";
        let mut out = Vec::with_capacity(comments.len());
        for batch in comments.chunks(25) {
            let user = batch
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    format!(
                        "{}: {}",
                        i + 1,
                        truncate_chars(&c.text.replace('\n', " "), 500)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            let raw: RawClasses = self
                .chat_json(
                    system,
                    &user,
                    r#"{"results": [{"n": 1, "label": "positive|neutral|negative|question|spam"}]}"#,
                    RETRIES,
                )
                .await?;
            out.extend(map_classes(batch, raw.results));
        }
        Ok(out)
    }

    /// Ranks clip candidates for shorts from a long video.
    pub async fn highlights(
        &self,
        segments: &[HighlightSegment],
        opts: &HighlightOptions,
    ) -> Result<Vec<Highlight>> {
        if segments.is_empty() {
            return Err(LocalAiError::InvalidInput(
                "Kein Transkript vorhanden.".into(),
            ));
        }
        #[derive(Deserialize)]
        struct Raw {
            clips: Vec<RawClip>,
        }
        let mut lines = String::new();
        for (i, s) in segments.iter().enumerate() {
            let line = format!(
                "[{i}] {}–{} (Energie {:.2}) {}\n",
                format_timestamp(s.start_ms),
                format_timestamp(s.end_ms),
                s.energy,
                s.text.trim()
            );
            if lines.len() + line.len() > MAX_INPUT_CHARS {
                break;
            }
            lines.push_str(&line);
        }
        let system = format!(
            "Du findest die besten Ausschnitte eines langen Videos für Shorts/Reels/TikTok. Jeder Ausschnitt ist \
             {min}–{max} Sekunden lang, in sich verständlich und beginnt mit einem starken Moment. Hohe Energie \
             ist ein Hinweis, aber der Inhalt zählt mehr. Gib bis zu {n} Ausschnitte als Segmentnummern \
             (start_segment bis end_segment, inklusive) zurück, mit score 0–100, einem Hook-Text auf {lang} \
             (max. 8 Wörter) und einer kurzen Begründung auf {lang}.",
            min = opts.min_ms / 1000,
            max = opts.max_ms / 1000,
            n = opts.count + 2,
            lang = self.lang(),
        );
        let raw: Raw = self
            .chat_json(
                &system,
                &lines,
                r#"{"clips": [{"start_segment": 0, "end_segment": 3, "score": 80, "hook": "string", "reason": "string"}]}"#,
                RETRIES,
            )
            .await?;
        Ok(normalize_clips(raw.clips, segments, opts))
    }

    /// 2–4 visual search keywords per segment for B-roll (batched by 40 segments).
    pub async fn broll_keywords(&self, segments: &[TimedText]) -> Result<Vec<SegmentKeywords>> {
        #[derive(Deserialize)]
        struct RawItem {
            #[serde(alias = "n")]
            index: usize,
            keywords: Vec<String>,
        }
        #[derive(Deserialize)]
        struct Raw {
            segments: Vec<RawItem>,
        }
        let system = format!(
            "Für jedes Segment: 0–4 kurze, konkrete, bildlich suchbare Stichwörter für Stock-Footage auf {lang} \
             (Gegenstände, Orte, Handlungen – keine abstrakten Begriffe). Segmente ohne passendes Bild bekommen \
             eine leere Liste.",
            lang = self.lang(),
        );
        let mut out = Vec::new();
        for (chunk_no, chunk) in segments.chunks(40).enumerate() {
            let offset = chunk_no * 40;
            let user = chunk
                .iter()
                .enumerate()
                .map(|(i, s)| format!("[{}] {}", offset + i, truncate_chars(&s.text, 400)))
                .collect::<Vec<_>>()
                .join("\n");
            let raw: Raw = self
                .chat_json(
                    &system,
                    &user,
                    r#"{"segments": [{"index": 0, "keywords": ["string"]}]}"#,
                    RETRIES,
                )
                .await?;
            for item in raw.segments {
                let Some(seg) = item.index.checked_sub(offset).and_then(|i| chunk.get(i)) else {
                    continue;
                };
                let mut seen = HashSet::new();
                let keywords: Vec<String> = item
                    .keywords
                    .into_iter()
                    .map(|k| truncate_chars(k.trim().trim_start_matches('#'), 40))
                    .filter(|k| !k.is_empty() && seen.insert(k.to_lowercase()))
                    .take(4)
                    .collect();
                if keywords.is_empty()
                    || out.iter().any(|o: &SegmentKeywords| o.index == item.index)
                {
                    continue;
                }
                out.push(SegmentKeywords {
                    index: item.index,
                    start_ms: seg.start_ms,
                    end_ms: seg.end_ms,
                    keywords,
                });
            }
        }
        out.sort_by_key(|k| k.index);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn timestamps() {
        assert_eq!(parse_timestamp(&json!("00:00")), Some(0));
        assert_eq!(parse_timestamp(&json!("1:02:03")), Some(3_723_000));
        assert_eq!(parse_timestamp(&json!("[04:05]")), Some(245_000));
        assert_eq!(parse_timestamp(&json!(12.5)), Some(12_500));
        assert_eq!(parse_timestamp(&json!("1:75")), None);
        assert_eq!(parse_timestamp(&json!("abc")), None);
        assert_eq!(parse_timestamp(&json!(-3)), None);
        assert_eq!(format_timestamp(65_000), "01:05");
        assert_eq!(format_timestamp(3_725_000), "1:02:05");
    }

    #[test]
    fn chapters_are_normalised_and_validated() {
        let raw = vec![
            (5_000, "Einleitung".to_string()),
            (125_000, "Werkzeug".to_string()),
            (60_000, "Vorbereitung".to_string()),
            (64_000, "Zu nah".to_string()),
            (200_000, "  ".to_string()),
            (295_000, "Zu spät für 10 s".to_string()),
            (400_000, "Nach dem Ende".to_string()),
        ];
        let ch = normalize_chapters(raw, 300_000);
        assert_eq!(
            ch,
            vec![
                Chapter {
                    start_ms: 0,
                    title: "Einleitung".into()
                },
                Chapter {
                    start_ms: 60_000,
                    title: "Vorbereitung".into()
                },
                Chapter {
                    start_ms: 125_000,
                    title: "Werkzeug".into()
                },
            ]
        );
        assert_eq!(validate_chapters(&ch, 300_000), Ok(()));
        assert_eq!(
            format_chapters(&ch),
            "00:00 Einleitung\n01:00 Vorbereitung\n02:05 Werkzeug"
        );

        assert_eq!(
            validate_chapters(&ch[..2], 300_000),
            Err(ChapterIssue::TooFew)
        );
        let mut bad = ch.clone();
        bad[0].start_ms = 1000;
        assert_eq!(
            validate_chapters(&bad, 300_000),
            Err(ChapterIssue::FirstNotZero)
        );
        let mut bad = ch.clone();
        bad[2].start_ms = 65_000;
        assert_eq!(
            validate_chapters(&bad, 300_000),
            Err(ChapterIssue::TooShort { index: 1 })
        );
        let mut bad = ch.clone();
        bad.swap(1, 2);
        assert_eq!(
            validate_chapters(&bad, 300_000),
            Err(ChapterIssue::NotAscending)
        );
    }

    #[test]
    fn hashtags_and_caption_limits() {
        let tags = normalize_hashtags(
            &[
                "#Kochen".into(),
                "kochen".into(),
                "Rezept Ideen".into(),
                "#2024".into(),
                "#Tipps!".into(),
            ],
            3,
        );
        assert_eq!(tags, vec!["#Kochen", "#Rezept", "#Ideen"]);

        let long = "Wort ".repeat(600);
        let c = finalize_caption(
            Platform::Tiktok,
            Some("ignoriert".into()),
            format!("{long}\n#extra #tags"),
            vec!["a".into(), "b".into()],
            5,
        );
        assert_eq!(c.title, None);
        assert!(c.full_text().chars().count() <= 2200);
        assert!(!c.text.contains('#'));
        assert!(c.full_text().ends_with("#a #b"));

        let yt = finalize_caption(
            Platform::Youtube,
            Some(format!("\"<Titel> {}\"", "x".repeat(200))),
            "Beschreibung <b>fett</b>".into(),
            vec![],
            3,
        );
        let title = yt.title.unwrap();
        assert!(title.chars().count() <= 100 && !title.contains('<'));
        assert_eq!(yt.text, "Beschreibung bfett/b");
    }

    #[test]
    fn sentiment_mapping() {
        let raw: RawClasses = serde_json::from_value(json!({"results": [
            {"n": 2, "label": "Frage"}, {"n": 1, "label": "positiv"}, {"n": 9, "label": "spam"},
            {"n": 3, "label": "weird"}
        ]}))
        .unwrap();
        let batch: Vec<CommentInput> = (1..=4)
            .map(|i| CommentInput {
                id: format!("c{i}"),
                text: String::new(),
            })
            .collect();
        let out = map_classes(&batch, raw.results);
        let labels: Vec<_> = out.iter().map(|c| (c.id.as_str(), c.sentiment)).collect();
        assert_eq!(
            labels,
            vec![
                ("c1", Sentiment::Positive),
                ("c2", Sentiment::Question),
                ("c3", Sentiment::Neutral),
                ("c4", Sentiment::Neutral),
            ]
        );
    }

    fn segs() -> Vec<HighlightSegment> {
        (0..20)
            .map(|i| HighlightSegment {
                start_ms: i * 10_000,
                end_ms: i * 10_000 + 10_000,
                text: format!("Satz {i}"),
                energy: if i == 5 { 0.9 } else { 0.3 },
            })
            .collect()
    }

    fn clip(a: usize, b: usize, score: f32) -> RawClip {
        RawClip {
            start_segment: a,
            end_segment: b,
            score,
            hook: "Hook".into(),
            reason: "Grund".into(),
        }
    }

    #[test]
    fn clips_are_normalised() {
        let out = normalize_clips(
            vec![
                clip(5, 5, 70.0),    // 10 s → grown to 20 s
                clip(0, 15, 90.0),   // 160 s → shrunk to 60 s
                clip(3, 6, 80.0),    // overlaps the 90 one → dropped
                clip(19, 19, 60.0),  // last segment → grown backwards
                clip(12, 10, 150.0), // swapped, score clamped
            ],
            &segs(),
            &HighlightOptions::default(),
        );
        let ranges: Vec<_> = out
            .iter()
            .map(|h| (h.start_ms, h.end_ms, h.score))
            .collect();
        assert_eq!(
            ranges,
            vec![
                (100_000, 130_000, 100.0),
                (0, 60_000, 90.0),
                (180_000, 200_000, 60.0),
            ]
        );
        for h in &out {
            let d = h.end_ms - h.start_ms;
            assert!((15_000..=60_000).contains(&d));
        }
    }

    #[test]
    fn truncation_prefers_word_boundary() {
        assert_eq!(truncate_chars("Hallo schöne Welt", 14), "Hallo schöne");
        assert_eq!(truncate_chars("abc", 10), "abc");
        assert_eq!(truncate_chars("Donaudampfschiff", 5), "Donau");
    }
}
