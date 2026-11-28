//! Music theory helpers: note names, keys, scales and chords.

use serde::{Deserialize, Serialize};

/// Musical scale (mode) used for scale-degree notes and diatonic chords.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    Major,
    #[default]
    Minor,
    HarmonicMinor,
    MelodicMinor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
    PentatonicMajor,
    PentatonicMinor,
    Blues,
    Chromatic,
}

impl Scale {
    pub fn intervals(self) -> &'static [i32] {
        match self {
            Scale::Major => &[0, 2, 4, 5, 7, 9, 11],
            Scale::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Scale::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Scale::MelodicMinor => &[0, 2, 3, 5, 7, 9, 11],
            Scale::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Scale::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Scale::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Scale::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Scale::Locrian => &[0, 1, 3, 5, 6, 8, 10],
            Scale::PentatonicMajor => &[0, 2, 4, 7, 9],
            Scale::PentatonicMinor => &[0, 3, 5, 7, 10],
            Scale::Blues => &[0, 3, 5, 6, 7, 10],
            Scale::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        }
    }

    /// Semitone offset of a 1-based scale degree (may exceed the scale length or be < 1).
    pub fn degree_offset(self, degree: i32) -> i32 {
        let iv = self.intervals();
        let n = iv.len() as i32;
        let d = degree - 1;
        let oct = d.div_euclid(n);
        let idx = d.rem_euclid(n) as usize;
        oct * 12 + iv[idx]
    }
}

/// Parse a pitch class like `C`, `F#`, `Eb`, `bb` (case-insensitive) into 0..=11.
pub fn parse_pitch_class(s: &str) -> Option<i32> {
    let mut chars = s.chars();
    let letter = chars.next()?.to_ascii_lowercase();
    let base: i32 = match letter {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let mut acc = 0;
    for c in chars {
        match c {
            '#' | 's' => acc += 1,
            'b' => acc -= 1,
            _ => return None,
        }
    }
    Some((base + acc).rem_euclid(12))
}

/// Parse a note name with octave (`c4` = MIDI 60, `eb2`, `f#3`, `a-1`). Returns MIDI note number.
pub fn parse_note(s: &str) -> Option<i32> {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    // Split letter+accidentals from octave number.
    let mut split = 1;
    while split < bytes.len() && (bytes[split] == b'#' || bytes[split] == b'b') {
        split += 1;
    }
    let pc = parse_pitch_class(&s[..split])?;
    let oct: i32 = s[split..].parse().ok()?;
    if !(-1..=9).contains(&oct) {
        return None;
    }
    Some(12 * (oct + 1) + pc)
}

/// MIDI note of the given pitch class in the given octave (`C4` = 60).
pub fn note_in_octave(pitch_class: i32, octave: i32) -> i32 {
    12 * (octave + 1) + pitch_class
}

pub fn midi_to_hz(note: f32) -> f32 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

pub fn note_name(midi: i32) -> String {
    const NAMES: [&str; 12] = [
        "c", "c#", "d", "eb", "e", "f", "f#", "g", "ab", "a", "bb", "b",
    ];
    format!(
        "{}{}",
        NAMES[midi.rem_euclid(12) as usize],
        midi.div_euclid(12) - 1
    )
}

/// Chord quality suffix (`c3:min7`). Returns semitone intervals above the root.
pub fn chord_intervals(quality: &str) -> Option<&'static [i32]> {
    Some(match quality {
        "maj" | "M" => &[0, 4, 7],
        "min" | "m" => &[0, 3, 7],
        "dim" => &[0, 3, 6],
        "aug" => &[0, 4, 8],
        "sus2" => &[0, 2, 7],
        "sus4" => &[0, 5, 7],
        "5" => &[0, 7, 12],
        "7" => &[0, 4, 7, 10],
        "maj7" => &[0, 4, 7, 11],
        "min7" | "m7" => &[0, 3, 7, 10],
        "dim7" => &[0, 3, 6, 9],
        "m7b5" => &[0, 3, 6, 10],
        "add9" => &[0, 4, 7, 14],
        "madd9" => &[0, 3, 7, 14],
        "maj9" => &[0, 4, 7, 11, 14],
        "min9" | "m9" => &[0, 3, 7, 10, 14],
        "6" => &[0, 4, 7, 9],
        "min6" | "m6" => &[0, 3, 7, 9],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes() {
        assert_eq!(parse_note("c4"), Some(60));
        assert_eq!(parse_note("a4"), Some(69));
        assert_eq!(parse_note("eb2"), Some(39));
        assert_eq!(parse_note("f#3"), Some(54));
        assert_eq!(parse_note("c-1"), Some(0));
        assert_eq!(parse_note("h3"), None);
        assert_eq!(note_name(39), "eb2");
        assert!((midi_to_hz(69.0) - 440.0).abs() < 1e-3);
    }

    #[test]
    fn degrees() {
        assert_eq!(Scale::Minor.degree_offset(1), 0);
        assert_eq!(Scale::Minor.degree_offset(3), 3);
        assert_eq!(Scale::Minor.degree_offset(8), 12);
        assert_eq!(Scale::Minor.degree_offset(0), -2);
        assert_eq!(Scale::PentatonicMinor.degree_offset(6), 12);
    }
}
