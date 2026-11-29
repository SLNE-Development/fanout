//! Line breaking for text overlays. `drawtext` draws one line and never wraps, so a caption longer than its
//! box ran off both sides of a 1080 px wide canvas. Text is measured with the font's own advances
//! (ttf-parser), broken into lines at spaces to fit the box width, and shrunk (down to half the size) when
//! the lines do not fit its height or a single word is wider than the box.

use std::path::Path;

/// Line height as a multiple of the font size.
pub const LINE_HEIGHT: f64 = 1.25;

/// Width of a string at a font size, in px.
pub struct Measure {
    font: Option<Vec<u8>>,
}

impl Measure {
    /// Reads the font file; unreadable fonts fall back to an average glyph width estimate.
    pub fn new(font: Option<&Path>) -> Measure {
        let font = font
            .and_then(|p| std::fs::read(p).ok())
            .filter(|b| ttf_parser::Face::parse(b, 0).is_ok());
        Measure { font }
    }

    pub fn width(&self, s: &str, size: f64) -> f64 {
        if let Some(face) = self
            .font
            .as_deref()
            .and_then(|b| ttf_parser::Face::parse(b, 0).ok())
        {
            let upem = face.units_per_em().max(1) as f64;
            let units: f64 = s
                .chars()
                .map(|c| {
                    face.glyph_index(c)
                        .and_then(|g| face.glyph_hor_advance(g))
                        .map(f64::from)
                        .unwrap_or(upem * 0.55)
                })
                .sum();
            units * size / upem
        } else {
            // Typical sans-serif: about 0.55 em per character.
            s.chars().count() as f64 * size * 0.55
        }
    }
}

/// Breaks `text` into lines that fit `max_w`; explicit newlines are kept. Words wider than the box stay
/// on their own line.
pub fn wrap(text: &str, size: f64, max_w: f64, m: &Measure) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.lines() {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let candidate = if cur.is_empty() {
                word.to_owned()
            } else {
                format!("{cur} {word}")
            };
            if cur.is_empty() || m.width(&candidate, size) <= max_w {
                cur = candidate;
            } else {
                lines.push(std::mem::take(&mut cur));
                cur = word.to_owned();
            }
        }
        lines.push(cur);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Font size and lines that fit a `max_w` × `max_h` box, starting at `size` and shrinking to at least half.
pub fn layout(text: &str, size: f64, max_w: f64, max_h: f64, m: &Measure) -> (f64, Vec<String>) {
    let min = (size * 0.5).max(4.0);
    let mut s = size;
    loop {
        let lines = wrap(text, s, max_w, m);
        let fits_w = lines.iter().all(|l| m.width(l, s) <= max_w);
        let fits_h = lines.len() as f64 * s * LINE_HEIGHT <= max_h.max(s * LINE_HEIGHT);
        if (fits_w && fits_h) || s <= min {
            return (s, lines);
        }
        s = (s * 0.9).max(min);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arial() -> Measure {
        Measure::new(Some(Path::new(r"C:\Windows\Fonts\arial.ttf")))
    }

    /// Regression: "Fanout QA – Größe & Übermaß: 100 %" at 64 px in a 972 px wide box was one line of about
    /// 1000 px and ran off the 1080 px canvas on both sides.
    #[test]
    fn long_caption_wraps_inside_its_box() {
        for m in [arial(), Measure::new(None)] {
            let text = "Fanout QA – Größe & Übermaß: 100 %";
            let (size, lines) = layout(text, 64.0, 972.0 * 0.8, 288.0, &m);
            assert!(lines.len() >= 2, "{lines:?}");
            assert!(
                lines.iter().all(|l| m.width(l, size) <= 972.0 * 0.8 + 0.5),
                "{lines:?}"
            );
            assert_eq!(lines.join(" "), text);
            assert_eq!(size, 64.0);
        }
    }

    #[test]
    fn shrinks_when_lines_do_not_fit_the_height() {
        let m = Measure::new(None);
        let (size, lines) = layout("eins zwei drei vier fünf sechs", 100.0, 300.0, 130.0, &m);
        assert!((50.0..100.0).contains(&size), "{size}");
        assert!(lines.len() as f64 * size * LINE_HEIGHT <= 130.0 || size == 50.0);
        // Short text stays one line at full size; explicit newlines are kept.
        assert_eq!(
            layout("Hallo", 64.0, 900.0, 200.0, &m),
            (64.0, vec!["Hallo".into()])
        );
        assert_eq!(wrap("a\nb", 64.0, 900.0, &m), vec!["a", "b"]);
    }
}
