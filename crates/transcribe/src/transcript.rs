//! Output model (mirrored in TypeScript by the Studio) and token → word merging.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transcript {
    /// ISO 639-1 code (`de`, `en`, …) – detected or forced.
    pub language: String,
    pub segments: Vec<Segment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub words: Vec<Word>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub start_ms: u64,
    pub end_ms: u64,
    /// The word without surrounding whitespace; punctuation stays attached (`Hallo,`).
    pub text: String,
    /// Mean token probability, 0..1.
    pub prob: f32,
}

impl Transcript {
    /// All words in order, across segments.
    pub fn words(&self) -> impl Iterator<Item = &Word> {
        self.segments.iter().flat_map(|s| s.words.iter())
    }

    /// End of the last segment.
    pub fn duration_ms(&self) -> u64 {
        self.segments.iter().map(|s| s.end_ms).max().unwrap_or(0)
    }

    /// Plain text, one segment per line.
    pub fn plain_text(&self) -> String {
        self.segments
            .iter()
            .map(|s| s.text.trim())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// One decoded (non-special) whisper token. Kept as bytes because multi-byte UTF-8 characters
/// (umlauts!) can be split across tokens.
#[derive(Debug, Clone)]
pub struct RawToken {
    pub bytes: Vec<u8>,
    pub start_ms: u64,
    pub end_ms: u64,
    pub prob: f32,
    /// DTW (cross-attention) time of the token, when the model was loaded with alignment heads. Much
    /// closer to when the token is spoken than `start_ms`/`end_ms`, which drift into pauses.
    pub dtw_ms: Option<u64>,
}

/// Whisper's non-speech output: annotations like `[Musik]`, `(Applaus)`, `*lacht*`, `♪ … ♪`, and the
/// subtitle credits it hallucinates on music/silence (trained on TV subtitles). Such segments must not become
/// subtitles – on clips with only music or noise every one of them was "[Musik]" or an invented sentence in
/// brackets.
pub fn is_non_speech(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let wrapped = |open: char, close: char| t.starts_with(open) && t.ends_with(close);
    if wrapped('[', ']') || wrapped('(', ')') || (t.len() > 1 && wrapped('*', '*')) {
        return true;
    }
    if t.chars().all(|c| !c.is_alphanumeric()) {
        return true; // "♪♪", "...", "-"
    }
    if t.starts_with(['♪', '♫', '🎵']) && t.ends_with(['♪', '♫', '🎵']) {
        return true;
    }
    let lower = t.to_lowercase();
    const CREDITS: &[&str] = &[
        "untertitel im auftrag des zdf",
        "untertitelung im auftrag des zdf",
        "untertitelung des zdf",
        "untertitel der amara.org-community",
        "untertitel von stephanie geiges",
        "subtitles by the amara.org community",
    ];
    CREDITS.iter().any(|c| lower.contains(c))
}

/// whisper.cpp's DTW times trail the spoken onset by roughly 100-250 ms; words start this much earlier.
pub const DTW_LEAD_MS: u64 = 120;
/// Longest a word may ring on after its last token's DTW time when a pause follows.
pub const DTW_TAIL_MS: u64 = 300;

/// Merges sub-word tokens into words. A token starting with a space begins a new word;
/// everything else (word pieces, punctuation, split UTF-8 bytes) is appended to the current word.
/// Timestamps are clamped to `[seg_start, seg_end]` and made monotonic.
pub fn merge_tokens(tokens: &[RawToken], seg_start: u64, seg_end: u64) -> Vec<Word> {
    struct Acc {
        bytes: Vec<u8>,
        start: u64,
        end: u64,
        probs: Vec<f32>,
        dtw_first: Option<u64>,
        dtw_last: Option<u64>,
    }
    let mut out: Vec<Acc> = Vec::new();
    for t in tokens {
        if t.bytes.is_empty() {
            continue;
        }
        let starts_word = t.bytes[0] == b' ' || out.is_empty();
        let is_punct_only = t
            .bytes
            .iter()
            .all(|b| b.is_ascii_punctuation() || *b == b' ')
            && !t.bytes.iter().all(|b| *b == b' ');
        if starts_word && !(is_punct_only && !out.is_empty() && !has_alnum(&t.bytes)) {
            out.push(Acc {
                bytes: t.bytes.clone(),
                start: t.start_ms,
                end: t.end_ms,
                probs: vec![t.prob],
                dtw_first: t.dtw_ms,
                dtw_last: t.dtw_ms,
            });
        } else if let Some(last) = out.last_mut() {
            last.bytes.extend_from_slice(&t.bytes);
            // Punctuation timing is unreliable; it must not stretch the word.
            if !is_punct_only {
                last.end = last.end.max(t.end_ms);
                last.probs.push(t.prob);
                if t.dtw_ms.is_some() {
                    last.dtw_last = t.dtw_ms;
                }
            }
        }
    }

    // Stray punctuation token at the start of a segment: attach to nothing.
    out.retain(|a| {
        String::from_utf8_lossy(&a.bytes)
            .chars()
            .any(|c| c.is_alphanumeric())
    });
    // With DTW times for every word: start = first token's DTW time (minus the lead), end = the next word's
    // start, at most DTW_TAIL_MS after the last token (so words do not stretch over pauses).
    if !out.is_empty() && out.iter().all(|a| a.dtw_first.is_some()) {
        let starts: Vec<u64> = out
            .iter()
            .map(|a| a.dtw_first.unwrap_or(0).saturating_sub(DTW_LEAD_MS))
            .collect();
        for (i, a) in out.iter_mut().enumerate() {
            let last = a.dtw_last.or(a.dtw_first).unwrap_or(0);
            let tail = last.max(starts[i]) + DTW_TAIL_MS;
            let next = starts.get(i + 1).copied().unwrap_or(u64::MAX);
            a.start = starts[i];
            a.end = tail.min(next).max(a.start);
        }
    }

    let mut words = Vec::with_capacity(out.len());
    let mut cursor = seg_start;
    for a in out {
        let text = String::from_utf8_lossy(&a.bytes).trim().to_string();
        let start = a.start.clamp(cursor, seg_end);
        let end = a.end.clamp(start, seg_end);
        cursor = start;
        let prob = a.probs.iter().sum::<f32>() / a.probs.len().max(1) as f32;
        words.push(Word {
            start_ms: start,
            end_ms: end,
            text,
            prob,
        });
    }
    words
}

fn has_alnum(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .any(|b| b.is_ascii_alphanumeric() || *b >= 0x80)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok(s: &[u8], a: u64, b: u64, p: f32) -> RawToken {
        RawToken {
            bytes: s.to_vec(),
            start_ms: a,
            end_ms: b,
            prob: p,
            dtw_ms: None,
        }
    }

    fn dtw(s: &[u8], a: u64, b: u64, d: u64) -> RawToken {
        RawToken {
            dtw_ms: Some(d),
            ..tok(s, a, b, 1.0)
        }
    }

    /// Regression: whisper's t0/t1 put "kleinen Test." 0.7-1.9 s into the pause after the sentence (seen
    /// on real speech); DTW times keep the words where they are spoken and do not stretch over the pause.
    #[test]
    fn dtw_times_win_and_do_not_cross_pauses() {
        let tokens = [
            dtw(b" Hallo", 150, 540, 380),
            dtw(b" kleinen", 3770, 4530, 2620),
            dtw(b" Test", 4530, 5000, 3060),
            dtw(b".", 5000, 5000, 4980),
        ];
        let w = merge_tokens(&tokens, 0, 5000);
        assert_eq!(w.len(), 3);
        assert_eq!(w[2].text, "Test.");
        assert_eq!(w[0].start_ms, 380 - DTW_LEAD_MS);
        assert_eq!(w[1].start_ms, 2620 - DTW_LEAD_MS);
        assert_eq!(w[1].end_ms, (2620 + DTW_TAIL_MS).min(3060 - DTW_LEAD_MS));
        // Last word ends shortly after its last spoken token, not at the segment end (punctuation ignored).
        assert_eq!(w[2].end_ms, 3060 + DTW_TAIL_MS);
        // Long gap to the next word: the first word is capped as well.
        assert_eq!(w[0].end_ms, 380 + DTW_TAIL_MS);
    }

    /// Regression: on clips with only a tone, noise or music whisper returned "[Musik]", "[Wunder]" and
    /// "[Wir haben ein paar Wunder, das ist ein ganzes Wunder.]", which make-video burned in as subtitles.
    #[test]
    fn non_speech_annotations_are_recognised() {
        for t in [
            "[Musik]",
            "[Wunder]",
            "[Wir haben ein paar Wunder, das ist ein ganzes Wunder.]",
            "(Applaus)",
            "*lacht*",
            "♪ La la la ♪",
            "♪♪",
            "...",
            "Untertitel im Auftrag des ZDF für funk, 2017",
            "Untertitel der Amara.org-Community",
        ] {
            assert!(is_non_speech(t), "{t}");
        }
        for t in [
            "Hallo und herzlich willkommen.",
            "Vielen Dank fürs Zuschauen und bis zum nächsten Mal.",
            "Das ZDF zeigt heute (live) das Spiel.",
            "",
        ] {
            assert!(!is_non_speech(t), "{t}");
        }
    }

    #[test]
    fn dtw_needs_every_word() {
        let tokens = [dtw(b" a", 0, 100, 500), tok(b" b", 100, 200, 1.0)];
        let w = merge_tokens(&tokens, 0, 1000);
        assert_eq!((w[0].start_ms, w[0].end_ms), (0, 100));
    }

    #[test]
    fn merges_pieces_and_punctuation() {
        let tokens = [
            tok(b" Hal", 0, 200, 0.9),
            tok(b"lo", 200, 400, 0.7),
            tok(b",", 400, 900, 0.5),
            tok(b" Welt", 500, 900, 1.0),
            tok(b"!", 900, 950, 1.0),
        ];
        let w = merge_tokens(&tokens, 0, 1000);
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].text, "Hallo,");
        assert_eq!((w[0].start_ms, w[0].end_ms), (0, 400));
        assert!((w[0].prob - 0.8).abs() < 1e-6);
        assert_eq!(w[1].text, "Welt!");
        assert_eq!((w[1].start_ms, w[1].end_ms), (500, 900));
    }

    #[test]
    fn joins_split_utf8() {
        // "über" with the two bytes of ü in separate tokens.
        let tokens = [
            tok(&[b' ', 0xC3], 0, 100, 1.0),
            tok(&[0xBC, b'b', b'e', b'r'], 100, 300, 1.0),
            tok(b" Nacht", 300, 600, 1.0),
        ];
        let w = merge_tokens(&tokens, 0, 600);
        assert_eq!(w[0].text, "über");
        assert_eq!(w[1].text, "Nacht");
    }

    #[test]
    fn clamps_and_orders_timestamps() {
        let tokens = [tok(b" a", 50, 30, 1.0), tok(b" b", 10, 2000, 1.0)];
        let w = merge_tokens(&tokens, 100, 1000);
        assert_eq!((w[0].start_ms, w[0].end_ms), (100, 100));
        assert_eq!((w[1].start_ms, w[1].end_ms), (100, 1000));
    }

    #[test]
    fn leading_punctuation_is_dropped() {
        let tokens = [tok(b" -", 0, 10, 1.0), tok(b" ja", 10, 200, 1.0)];
        let w = merge_tokens(&tokens, 0, 200);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].text, "ja");
    }
}
