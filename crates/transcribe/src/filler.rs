//! Filler-word and pause detection → cut suggestions for the editor.

use serde::{Deserialize, Serialize};

use crate::transcript::{Transcript, Word};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// Pure hesitation sound (`ähm`, `uh`) – safe to cut.
    High,
    /// Word that is often, but not always, a filler (`also`, `halt`, `like`) – only flagged when it is
    /// set off by a comma or a pause; the UI should ask before cutting.
    Low,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CutKind {
    Filler {
        word: String,
        confidence: Confidence,
    },
    Pause {
        gap_ms: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CutSuggestion {
    pub start_ms: u64,
    pub end_ms: u64,
    /// Nested object `{"kind": "filler", "word", "confidence"}` / `{"kind": "pause", "gap_ms"}` – the shape
    /// the Studio (`CutSuggestion` in apps/studio/src/lib/engine.ts) and the CLI read.
    pub kind: CutKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CutOptions {
    pub fillers: bool,
    /// Include low-confidence fillers (`also`, `halt`, …).
    pub soft_fillers: bool,
    pub pauses: bool,
    /// Gaps between words longer than this are pauses.
    pub pause_threshold_ms: u64,
    /// Silence kept on each side of a cut pause so speech does not sound clipped.
    pub pause_keep_ms: u64,
    /// A soft filler counts when the gap before or after it is at least this long.
    pub soft_gap_ms: u64,
}

impl Default for CutOptions {
    fn default() -> Self {
        Self {
            fillers: true,
            soft_fillers: true,
            pauses: true,
            pause_threshold_ms: 700,
            pause_keep_ms: 150,
            soft_gap_ms: 250,
        }
    }
}

// Hesitation sounds after collapsing repeated letters (`ääähmmm` → `ähm`).
const HARD_DE: &[&str] = &["äh", "ähm", "öh", "öhm", "ehm", "hm", "ähem"];
const HARD_EN: &[&str] = &["uh", "um", "uhm", "erm", "hm", "ah", "er"];
// "eh" is how whisper often writes a spoken "äh" ("Eh, heute …"), but it is also a word ("ist eh egal"),
// so it only counts when set off.
const SOFT_DE: &[&str] = &[
    "also",
    "halt",
    "quasi",
    "sozusagen",
    "irgendwie",
    "naja",
    "eh",
];
const SOFT_EN: &[&str] = &["like", "basically", "actually", "so", "well", "literally"];
// Hard fillers recognised in any language (unambiguous sounds).
const HARD_ANY: &[&str] = &["äh", "ähm", "öhm", "ehm", "hm", "uhm", "erm"];

/// Lowercases, strips punctuation and collapses repeated letters.
fn normalize(word: &str) -> String {
    let mut out = String::new();
    let mut last = None;
    for c in word.chars().flat_map(char::to_lowercase) {
        if !c.is_alphanumeric() {
            continue;
        }
        if Some(c) != last {
            out.push(c);
        }
        last = Some(c);
    }
    out
}

fn ends_with_pause_mark(word: &str) -> bool {
    word.trim_end().ends_with([',', '…', '-', '–']) || word.trim_end().ends_with("...")
}

/// Classifies a single word for the transcript `language` (ISO code).
pub fn filler_confidence(word: &str, language: &str) -> Option<Confidence> {
    let n = normalize(word);
    if n.is_empty() {
        return None;
    }
    let lang = language.to_ascii_lowercase();
    let (hard, soft): (&[&str], &[&str]) = match lang.as_str() {
        "de" => (HARD_DE, SOFT_DE),
        "en" => (HARD_EN, SOFT_EN),
        _ => (HARD_ANY, &[]),
    };
    // `normalize` collapses double letters, so compare against collapsed list entries as well.
    let matches = |list: &[&str]| list.iter().any(|f| normalize(f) == n);
    if matches(hard) {
        Some(Confidence::High)
    } else if matches(soft) {
        Some(Confidence::Low)
    } else {
        None
    }
}

/// Finds filler words and long pauses. Results are sorted and non-overlapping.
pub fn suggest_cuts(t: &Transcript, opts: &CutOptions) -> Vec<CutSuggestion> {
    let words: Vec<&Word> = t.words().collect();
    let mut out = Vec::new();

    if opts.fillers {
        for (i, w) in words.iter().enumerate() {
            let Some(conf) = filler_confidence(&w.text, &t.language) else {
                continue;
            };
            if conf == Confidence::Low {
                if !opts.soft_fillers {
                    continue;
                }
                let gap_before = i
                    .checked_sub(1)
                    .map(|p| w.start_ms.saturating_sub(words[p].end_ms))
                    .unwrap_or(u64::MAX);
                let gap_after = words
                    .get(i + 1)
                    .map(|n| n.start_ms.saturating_sub(w.end_ms))
                    .unwrap_or(u64::MAX);
                let set_off = ends_with_pause_mark(&w.text)
                    || gap_before >= opts.soft_gap_ms
                    || gap_after >= opts.soft_gap_ms;
                // A soft word at the very end of the transcript is usually meaningful ("…, also.").
                if !set_off || i + 1 == words.len() {
                    continue;
                }
            }
            out.push(CutSuggestion {
                start_ms: w.start_ms,
                end_ms: w.end_ms,
                kind: CutKind::Filler {
                    word: w.text.clone(),
                    confidence: conf,
                },
            });
        }
    }

    if opts.pauses {
        let mut push_gap = |from: u64, to: u64| {
            let gap = to.saturating_sub(from);
            if gap > opts.pause_threshold_ms && gap > 2 * opts.pause_keep_ms {
                out.push(CutSuggestion {
                    start_ms: from + opts.pause_keep_ms,
                    end_ms: to - opts.pause_keep_ms,
                    kind: CutKind::Pause { gap_ms: gap },
                });
            }
        };
        if let Some(first) = words.first() {
            push_gap(0, first.start_ms);
        }
        for pair in words.windows(2) {
            push_gap(pair[0].end_ms, pair[1].start_ms);
        }
    }

    out.sort_by_key(|c| (c.start_ms, c.end_ms));
    // Drop suggestions overlapping an earlier one (fillers win over pauses at the same spot).
    let mut result: Vec<CutSuggestion> = Vec::with_capacity(out.len());
    for c in out {
        if result.last().is_some_and(|p| c.start_ms < p.end_ms) {
            continue;
        }
        result.push(c);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Segment;

    fn t(lang: &str, words: &[(&str, u64, u64)]) -> Transcript {
        Transcript {
            language: lang.into(),
            segments: vec![Segment {
                start_ms: 0,
                end_ms: words.last().map(|w| w.2).unwrap_or(0),
                text: String::new(),
                words: words
                    .iter()
                    .map(|(s, a, b)| Word {
                        start_ms: *a,
                        end_ms: *b,
                        text: (*s).into(),
                        prob: 1.0,
                    })
                    .collect(),
            }],
        }
    }

    #[test]
    fn classifies_words() {
        assert_eq!(filler_confidence("Ähm,", "de"), Some(Confidence::High));
        assert_eq!(filler_confidence("äääähmmm", "de"), Some(Confidence::High));
        assert_eq!(filler_confidence("öhm", "de"), Some(Confidence::High));
        assert_eq!(filler_confidence("also", "de"), Some(Confidence::Low));
        assert_eq!(filler_confidence("Eh,", "de"), Some(Confidence::Low));
        // German "um" is a preposition, never a filler.
        assert_eq!(filler_confidence("um", "de"), None);
        assert_eq!(filler_confidence("um", "en"), Some(Confidence::High));
        assert_eq!(filler_confidence("Umsatz", "de"), None);
        assert_eq!(filler_confidence("Haltung", "de"), None);
        assert_eq!(filler_confidence("ähm", "fr"), Some(Confidence::High));
        assert_eq!(filler_confidence("...", "de"), None);
    }

    #[test]
    fn soft_fillers_need_a_break() {
        // "also" glued into a sentence → kept; "also," set off by a comma → suggested.
        let tr = t(
            "de",
            &[
                ("Das", 0, 200),
                ("ist", 200, 400),
                ("also", 400, 600),
                ("gut.", 600, 800),
                ("Also,", 800, 1000),
                ("ähm", 1000, 1300),
                ("weiter", 1300, 1600),
                ("halt", 1600, 1800),
            ],
        );
        let cuts = suggest_cuts(&tr, &CutOptions::default());
        let words: Vec<_> = cuts
            .iter()
            .map(|c| match &c.kind {
                CutKind::Filler { word, confidence } => (word.as_str(), *confidence),
                CutKind::Pause { .. } => ("<pause>", Confidence::High),
            })
            .collect();
        assert_eq!(
            words,
            vec![("Also,", Confidence::Low), ("ähm", Confidence::High)]
        );
        assert_eq!((cuts[1].start_ms, cuts[1].end_ms), (1000, 1300));
    }

    #[test]
    fn pauses_from_gaps() {
        let tr = t(
            "de",
            &[
                ("Hallo", 1000, 1400),
                ("du", 1500, 1700),
                ("da", 3700, 4000),
            ],
        );
        let cuts = suggest_cuts(&tr, &CutOptions::default());
        assert_eq!(
            cuts,
            vec![
                CutSuggestion {
                    start_ms: 150,
                    end_ms: 850,
                    kind: CutKind::Pause { gap_ms: 1000 }
                },
                CutSuggestion {
                    start_ms: 1850,
                    end_ms: 3550,
                    kind: CutKind::Pause { gap_ms: 2000 }
                },
            ]
        );
        let none = suggest_cuts(
            &tr,
            &CutOptions {
                pauses: false,
                ..Default::default()
            },
        );
        assert!(none.is_empty());
    }

    #[test]
    /// Regression: the suggestion used to be flattened (`"kind":"filler","word":…` on the top level) while
    /// the Studio reads `c.kind.kind` / `c.kind.word` – every filler showed up as a "Pause" marker there and
    /// `fanout cuts` printed "?" for every row.
    fn serializes_nested_kind() {
        let c = CutSuggestion {
            start_ms: 1,
            end_ms: 2,
            kind: CutKind::Filler {
                word: "äh".into(),
                confidence: Confidence::High,
            },
        };
        assert_eq!(
            serde_json::to_string(&c).unwrap(),
            r#"{"start_ms":1,"end_ms":2,"kind":{"kind":"filler","word":"äh","confidence":"high"}}"#
        );
        let pause = CutSuggestion {
            start_ms: 1,
            end_ms: 2,
            kind: CutKind::Pause { gap_ms: 900 },
        };
        let v = serde_json::to_value(&pause).unwrap();
        assert_eq!(v["kind"]["kind"], "pause");
        assert_eq!(v["kind"]["gap_ms"], 900);
        let back: CutSuggestion = serde_json::from_value(v).unwrap();
        assert_eq!(back, pause);
    }
}
