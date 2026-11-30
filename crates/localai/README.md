# fanout-localai

Client for a **local** OpenAI-compatible chat endpoint plus Fanout's prompt helpers. Works with Ollama
(default `http://127.0.0.1:11434/v1`), LM Studio (`http://127.0.0.1:1234/v1`) and the llama.cpp server
(`http://127.0.0.1:8080/v1`). No API key, no cloud.

## Privacy guarantees

* Requests go **only** to `LocalAiConfig::base_url`. Loopback hosts (`127.0.0.0/8`, `::1`, `localhost`) are
  accepted; anything else fails with `RemoteNotAllowed` unless `allow_remote: true` (e.g. a GPU box in the
  LAN – make that an explicit setting in the UI).
* Redirects are never followed, system proxies are ignored, URLs with credentials are rejected.

## Configuration

```rust
LocalAiConfig {
    base_url: "http://127.0.0.1:11434/v1".into(),
    model: "qwen2.5:7b-instruct".into(),   // DEFAULT_MODEL, only a suggestion
    timeout_secs: 300, connect_timeout_secs: 3,
    allow_remote: false,
    thinking: false,          // false → sends reasoning_effort:"none" (Ollama) – much faster on qwen3.x
    temperature: 0.4,
    output_language: "de".into(),
}
```

All fields are serde with defaults, so the Studio can store the struct in its settings as JSON.

## API

```rust
let ai = LocalAi::new(cfg)?;                       // validates the URL

let h: Health = ai.health().await?;                // { base_url, models, model_available }
let models = ai.list_models().await?;              // /v1/models, falls back to Ollama /api/tags

let text = ai.chat(&[Message::system(".."), Message::user("..")], &ChatOptions::default()).await?;
let text = ai.chat_stream(&msgs, &ChatOptions::default(), |delta| emit(delta)).await?;
let v: MyType = ai.chat_json(system, user, r#"{"field": "string"}"#, 2).await?;   // schema in prompt + retries
```

`chat_json` asks for `response_format: json_object`, extracts JSON from the answer (`json::extract_json`
strips `<think>` blocks, Markdown fences and chatter, removes trailing commas, fixes `True/False/None`,
closes truncated output) and, if parsing still fails, tells the model what was wrong and retries. Servers
that reject the optional fields (`response_format`, `reasoning_effort`) with 400/422 are retried once
without them, and the client remembers that.

### Prompt helpers (German output by default)

| Method | Returns | Guarantees |
|--------|---------|------------|
| `caption(Platform, &CaptionRequest)` | `PlatformCaption { platform, title, text, hashtags }` | YouTube title ≤ 100, description ≤ 5000, TikTok/Instagram ≤ 2200 incl. hashtags, hashtag counts (YT 15, TT 10, IG 30), normalised `#Tags`, no `<>` on YouTube. `full_text()` joins text + tags. |
| `title_variants(Platform, content, n, brand_voice)` | `Vec<String>` (2–10) | deduplicated, ≤ 100 chars |
| `chapters(&[TimedText])` | `Vec<Chapter { start_ms, title }>` | first at 0, ascending, ≥ 10 s apart, inside the video; run `validate_chapters` before publishing (needs ≥ 3), `format_chapters` → `00:00 Intro` lines |
| `classify_comments(&[CommentInput { id, text }])` | `Vec<CommentClass { id, sentiment }>` | one result per input in order; `Sentiment` = `positive` \| `neutral` \| `negative` \| `question` \| `spam` (unknown → `neutral`); batches of 25 |
| `highlights(&[HighlightSegment { start_ms, end_ms, text, energy }], &HighlightOptions)` | `Vec<Highlight { start_ms, end_ms, score, hook, reason }>` | snapped to segment boundaries, `min_ms..=max_ms` (15–60 s), no overlaps, sorted by score |
| `broll_keywords(&[TimedText])` | `Vec<SegmentKeywords { index, start_ms, end_ms, keywords }>` | ≤ 4 keywords, only segments with keywords; batches of 40 |

`CaptionRequest { content, topic, brand_voice, hashtags }` – `brand_voice` is free text from the user and is
quoted into the system prompt. Transcript input is capped at `prompts::MAX_INPUT_CHARS` (12 000).
The pure post-processing functions (`normalize_chapters`, `validate_chapters`, `prompts::normalize_clips`,
`prompts::finalize_caption`, `prompts::normalize_hashtags`, `prompts::parse_timestamp`) are public for reuse.

### Errors

`LocalAiError` – `Display` is the German UI message:

| Variant | Message |
|---------|---------|
| `NotRunning { url, detail }` | Lokale KI nicht gefunden – Ollama starten oder in den Einstellungen eine Adresse angeben. |
| `ModelMissing(name)` | Das KI-Modell „name“ ist nicht installiert. Bitte in Ollama laden (ollama pull name). |
| `BadOutput(detail)` | Die lokale KI hat keine brauchbare Antwort geliefert. Bitte erneut versuchen. |
| `Timeout` | Die lokale KI hat zu lange gebraucht. |
| `Http { status, body }` | Die lokale KI hat einen Fehler gemeldet. |
| `InvalidUrl(url)`, `RemoteNotAllowed(url)`, `InvalidInput(msg)` | see `error.rs` |

## Tests

```sh
cargo test -p fanout-localai                        # unit tests + Ollama tests (skip if Ollama is not running)
FANOUT_LOCALAI_MODEL=qwen2.5:7b-instruct cargo test -p fanout-localai --test ollama -- --nocapture
```

`FANOUT_LOCALAI_URL` points the integration tests at another endpoint; without `FANOUT_LOCALAI_MODEL` the
first installed model is used.
