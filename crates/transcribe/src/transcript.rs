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
}

/// Merges sub-word tokens into words. A token starting with a space begins a new word;
/// everything else (word pieces, punctuation, split UTF-8 bytes) is appended to the current word.
/// Timestamps are clamped to `[seg_start, seg_end]` and made monotonic.
pub fn merge_tokens(tokens: &[RawToken], seg_start: u64, seg_end: u64) -> Vec<Word> {
    struct Acc {
        bytes: Vec<u8>,
        start: u64,
        end: u64,
        probs: Vec<f32>,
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
            });
        } else if let Some(last) = out.last_mut() {
            last.bytes.extend_from_slice(&t.bytes);
            // Punctuation timing is unreliable; it must not stretch the word.
            if !is_punct_only {
                last.end = last.end.max(t.end_ms);
                last.probs.push(t.prob);
            }
        }
    }

    let mut words = Vec::with_capacity(out.len());
    let mut cursor = seg_start;
    for a in out {
        let text = String::from_utf8_lossy(&a.bytes).trim().to_string();
        if text.is_empty() || !text.chars().any(|c| c.is_alphanumeric()) {
            // Stray punctuation token at the start of a segment: attach to nothing.
            continue;
        }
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
        }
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
