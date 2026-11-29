//! Subtitle export: SRT, WebVTT and styled ASS (with karaoke variants).

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::transcript::{Transcript, Word};

// ---------------------------------------------------------------------------------------------
// Cue building
// ---------------------------------------------------------------------------------------------

/// How words are grouped into on-screen cues.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CueOptions {
    pub max_chars_per_line: usize,
    pub max_lines: usize,
    /// A silence longer than this starts a new cue.
    pub max_gap_ms: u64,
    /// A cue never lasts longer than this.
    pub max_duration_ms: u64,
}

impl Default for CueOptions {
    fn default() -> Self {
        Self {
            max_chars_per_line: 42,
            max_lines: 2,
            max_gap_ms: 1200,
            max_duration_ms: 7000,
        }
    }
}

/// One subtitle cue: lines of timed words.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub lines: Vec<Vec<Word>>,
}

impl Cue {
    fn words(&self) -> impl Iterator<Item = &Word> {
        self.lines.iter().flatten()
    }

    /// Plain text with `sep` between lines.
    pub fn text(&self, sep: &str) -> String {
        self.lines
            .iter()
            .map(|l| {
                l.iter()
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join(sep)
    }
}

/// Segments without word timestamps get evenly spread pseudo-words so every export path works.
fn segment_words(seg: &crate::Segment) -> Vec<Word> {
    if !seg.words.is_empty() {
        return seg.words.clone();
    }
    let parts: Vec<&str> = seg.text.split_whitespace().collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let total_chars: usize = parts
        .iter()
        .map(|p| p.chars().count())
        .sum::<usize>()
        .max(1);
    let dur = seg.end_ms.saturating_sub(seg.start_ms);
    let mut t = seg.start_ms;
    let mut acc = 0usize;
    parts
        .iter()
        .map(|p| {
            acc += p.chars().count();
            let end = seg.start_ms + dur * acc as u64 / total_chars as u64;
            let w = Word {
                start_ms: t,
                end_ms: end,
                text: (*p).to_string(),
                prob: 1.0,
            };
            t = end;
            w
        })
        .collect()
}

/// Groups the transcript's words into cues. Segment ends always close a cue.
pub fn build_cues(t: &Transcript, opts: &CueOptions) -> Vec<Cue> {
    let max_chars = opts.max_chars_per_line.max(1);
    let max_lines = opts.max_lines.max(1);
    let mut cues: Vec<Cue> = Vec::new();

    for seg in &t.segments {
        let mut lines: Vec<Vec<Word>> = Vec::new();
        let flush = |lines: &mut Vec<Vec<Word>>, cues: &mut Vec<Cue>| {
            if lines.is_empty() {
                return;
            }
            let start = lines[0][0].start_ms;
            let end = lines
                .last()
                .and_then(|l| l.last())
                .map(|w| w.end_ms)
                .unwrap_or(start);
            cues.push(Cue {
                start_ms: start,
                end_ms: end.max(start),
                lines: std::mem::take(lines),
            });
        };
        for w in segment_words(seg) {
            if let Some(last) = lines.last().and_then(|l| l.last()) {
                let first_start = lines[0][0].start_ms;
                if w.start_ms.saturating_sub(last.end_ms) > opts.max_gap_ms
                    || w.end_ms.saturating_sub(first_start) > opts.max_duration_ms
                {
                    flush(&mut lines, &mut cues);
                }
            }
            let wlen = w.text.chars().count();
            let fits = lines
                .last()
                .is_some_and(|l| line_len(l) + 1 + wlen <= max_chars);
            if fits {
                lines.last_mut().expect("non-empty").push(w);
            } else if lines.len() < max_lines {
                lines.push(vec![w]);
            } else {
                flush(&mut lines, &mut cues);
                lines.push(vec![w]);
            }
        }
        flush(&mut lines, &mut cues);
    }

    // Minimum display time of 300 ms where the next cue leaves room; never overlap.
    for i in 0..cues.len() {
        let next_start = cues.get(i + 1).map(|c| c.start_ms).unwrap_or(u64::MAX);
        let c = &mut cues[i];
        if c.end_ms < c.start_ms + 300 {
            c.end_ms = (c.start_ms + 300).min(next_start).max(c.end_ms);
        }
        if c.end_ms > next_start {
            c.end_ms = next_start;
        }
    }
    cues
}

fn line_len(line: &[Word]) -> usize {
    line.iter().map(|w| w.text.chars().count()).sum::<usize>() + line.len().saturating_sub(1)
}

// ---------------------------------------------------------------------------------------------
// SRT / WebVTT
// ---------------------------------------------------------------------------------------------

fn split_ms(ms: u64) -> (u64, u64, u64, u64) {
    (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

pub fn format_srt_time(ms: u64) -> String {
    let (h, m, s, f) = split_ms(ms);
    format!("{h:02}:{m:02}:{s:02},{f:03}")
}

pub fn format_vtt_time(ms: u64) -> String {
    let (h, m, s, f) = split_ms(ms);
    format!("{h:02}:{m:02}:{s:02}.{f:03}")
}

/// ASS uses `H:MM:SS.cc` (centiseconds).
pub fn format_ass_time(ms: u64) -> String {
    let (h, m, s, f) = split_ms(ms);
    format!("{h}:{m:02}:{s:02}.{:02}", f / 10)
}

pub fn to_srt(t: &Transcript, opts: &CueOptions) -> String {
    let mut out = String::new();
    for (i, c) in build_cues(t, opts).iter().enumerate() {
        let _ = write!(
            out,
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            format_srt_time(c.start_ms),
            format_srt_time(c.end_ms),
            c.text("\n")
        );
    }
    out
}

pub fn to_vtt(t: &Transcript, opts: &CueOptions) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for c in build_cues(t, opts) {
        let text = c
            .text("\n")
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let _ = write!(
            out,
            "{} --> {}\n{}\n\n",
            format_vtt_time(c.start_ms),
            format_vtt_time(c.end_ms),
            text
        );
    }
    out
}

// ---------------------------------------------------------------------------------------------
// ASS
// ---------------------------------------------------------------------------------------------

/// sRGB colour with opacity (`a` = 255 is opaque). Serialised as `#RRGGBB` or `#RRGGBBAA`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parses `#RRGGBB` / `#RRGGBBAA` (the `#` is optional).
    pub fn parse(s: &str) -> Option<Self> {
        let h = s.trim().trim_start_matches('#');
        if !(h.len() == 6 || h.len() == 8) || !h.is_ascii() {
            return None;
        }
        let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        Some(Self {
            r: p(0)?,
            g: p(2)?,
            b: p(4)?,
            a: if h.len() == 8 { p(6)? } else { 255 },
        })
    }

    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
        }
    }

    /// Style colour: `&HAABBGGRR` with ASS's inverted alpha (00 = opaque).
    pub fn ass_style(self) -> String {
        format!(
            "&H{:02X}{:02X}{:02X}{:02X}",
            255 - self.a,
            self.b,
            self.g,
            self.r
        )
    }

    /// Override-tag colour: `&HBBGGRR&`.
    pub fn ass_tag(self) -> String {
        format!("&H{:02X}{:02X}{:02X}&", self.b, self.g, self.r)
    }
}

impl Serialize for Color {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Color::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("invalid colour {s:?}")))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    #[default]
    Bottom,
    Center,
    Top,
}

/// How words are animated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum KaraokeMode {
    /// Static cues.
    #[default]
    None,
    /// Classic karaoke fill: one event per cue with `\k` timings; spoken words switch to the highlight
    /// colour and stay highlighted.
    Karaoke,
    /// One event per word: the whole cue is shown, only the current word is in the highlight colour.
    WordHighlight,
    /// Like `WordHighlight`, and the current word briefly pops (scales up, then settles).
    WordPop,
}

/// Burned-in / exported subtitle look. Mirrored in TypeScript (`Subtitles.style` of the Project).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleStyle {
    pub font_family: String,
    /// Font size in pixels of the script resolution (`PlayResY`).
    pub font_size: u32,
    pub bold: bool,
    pub primary_color: Color,
    pub highlight_color: Color,
    pub outline_color: Color,
    /// Shadow / box colour.
    pub back_color: Color,
    pub outline_width: f32,
    pub shadow: f32,
    pub position: Position,
    /// Vertical distance from the edge (bottom/top) in pixels; ignored for `Center`.
    pub margin: u32,
    /// Horizontal safe margin in pixels.
    pub margin_h: u32,
    pub max_chars_per_line: usize,
    pub max_lines: usize,
    pub uppercase: bool,
    pub karaoke: KaraokeMode,
    /// Draws an opaque box in `back_color` behind each line instead of an outline (ASS `BorderStyle` 3);
    /// `outline_width` is then the box padding.
    pub background_box: bool,
}

impl Default for SubtitleStyle {
    /// Short-form look: bold white text, black outline, yellow highlight, lower third.
    fn default() -> Self {
        Self {
            font_family: "Arial".into(),
            font_size: 72,
            bold: true,
            primary_color: Color::rgb(255, 255, 255),
            highlight_color: Color::rgb(255, 212, 0),
            outline_color: Color::rgb(0, 0, 0),
            back_color: Color::rgba(0, 0, 0, 128),
            outline_width: 4.0,
            shadow: 0.0,
            position: Position::Bottom,
            margin: 220,
            margin_h: 60,
            max_chars_per_line: 24,
            max_lines: 2,
            uppercase: false,
            karaoke: KaraokeMode::None,
            background_box: false,
        }
    }
}

impl SubtitleStyle {
    pub fn cue_options(&self) -> CueOptions {
        CueOptions {
            max_chars_per_line: self.max_chars_per_line,
            max_lines: self.max_lines,
            ..CueOptions::default()
        }
    }

    fn alignment(&self) -> u8 {
        match self.position {
            Position::Bottom => 2,
            Position::Center => 5,
            Position::Top => 8,
        }
    }
}

/// Escapes cue text for an ASS `Dialogue` line: no override tags (`{`/`}`), no stray backslash
/// sequences, control characters dropped, line breaks become `\N`.
fn ass_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push('\u{FF3C}'), // fullwidth backslash: looks alike, is not a tag
            '{' => out.push('('),
            '}' => out.push(')'),
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push_str("\\N");
                }
            }
            '\n' => out.push_str("\\N"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Font names go into the `[V4+ Styles]` line: allowlist letters, digits, space and `- _ . '`;
/// commas (field separators) become spaces, everything else is dropped.
fn sanitize_font(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c == ',' || c.is_control() { ' ' } else { c })
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '\''))
        .collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        "Arial".into()
    } else {
        cleaned.chars().take(64).collect()
    }
}

fn fmt_num(v: f32) -> String {
    let v = if v.is_finite() {
        v.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let r = (v * 100.0).round() / 100.0;
    if r.fract() == 0.0 {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

/// Renders an ASS script for a `width`×`height` canvas (e.g. 1080×1920 for shorts).
pub fn to_ass(t: &Transcript, style: &SubtitleStyle, width: u32, height: u32) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "[Script Info]\n\
         ; Generated by Fanout\n\
         ScriptType: v4.00+\n\
         PlayResX: {width}\n\
         PlayResY: {height}\n\
         WrapStyle: 2\n\
         ScaledBorderAndShadow: yes\n\
         YCbCr Matrix: None\n\
         \n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, \
         Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, \
         Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Default,{font},{size},{pc},{sc},{oc},{bc},{bold},0,0,0,100,100,0,0,{bs},{ow},{sh},{al},{mh},{mh},{mv},1\n\
         \n\
         [Events]\n\
         Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        font = sanitize_font(&style.font_family),
        size = style.font_size,
        pc = style.primary_color.ass_style(),
        sc = style.highlight_color.ass_style(),
        // With BorderStyle 3 libass fills the box with the outline colour.
        oc = if style.background_box {
            style.back_color.ass_style()
        } else {
            style.outline_color.ass_style()
        },
        bc = style.back_color.ass_style(),
        bs = if style.background_box { 3 } else { 1 },
        bold = if style.bold { -1 } else { 0 },
        ow = fmt_num(style.outline_width),
        sh = fmt_num(style.shadow),
        al = style.alignment(),
        mh = style.margin_h,
        mv = if style.position == Position::Center {
            0
        } else {
            style.margin
        },
    );

    let word_text = |w: &Word| {
        let s = ass_escape(&w.text);
        if style.uppercase { s.to_uppercase() } else { s }
    };
    let dialogue = |out: &mut String, start: u64, end: u64, text: &str| {
        let _ = writeln!(
            out,
            "Dialogue: 0,{},{},Default,,0,0,0,,{}",
            format_ass_time(start),
            format_ass_time(end),
            text
        );
    };

    for cue in build_cues(t, &style.cue_options()) {
        match style.karaoke {
            KaraokeMode::None => {
                let text = cue
                    .lines
                    .iter()
                    .map(|l| l.iter().map(word_text).collect::<Vec<_>>().join(" "))
                    .collect::<Vec<_>>()
                    .join("\\N");
                dialogue(&mut out, cue.start_ms, cue.end_ms, &text);
            }
            KaraokeMode::Karaoke => {
                // \k fills from SecondaryColour to PrimaryColour, so swap them for this event.
                let mut text = format!(
                    "{{\\1c{}\\2c{}}}",
                    style.highlight_color.ass_tag(),
                    style.primary_color.ass_tag()
                );
                let words: Vec<&Word> = cue.words().collect();
                let mut cursor = cue.start_ms;
                let mut idx = 0;
                for (li, line) in cue.lines.iter().enumerate() {
                    if li > 0 {
                        text.push_str("\\N");
                    }
                    for (wi, w) in line.iter().enumerate() {
                        let next = words.get(idx + 1).map(|n| n.start_ms).unwrap_or(cue.end_ms);
                        // Lead-in silence before the very first word.
                        let lead = w.start_ms.saturating_sub(cursor) / 10;
                        if lead > 0 {
                            let _ = write!(text, "{{\\k{lead}}}");
                        }
                        let dur = next.max(w.start_ms).saturating_sub(w.start_ms.max(cursor)) / 10;
                        let sep = if wi + 1 < line.len() { " " } else { "" };
                        let _ = write!(text, "{{\\k{dur}}}{}{sep}", word_text(w));
                        cursor = next.max(cursor);
                        idx += 1;
                    }
                }
                dialogue(&mut out, cue.start_ms, cue.end_ms, &text);
            }
            KaraokeMode::WordHighlight | KaraokeMode::WordPop => {
                let words: Vec<&Word> = cue.words().collect();
                let open = if style.karaoke == KaraokeMode::WordPop {
                    format!(
                        "{{\\c{}\\fscx120\\fscy120\\t(0,120,\\fscx105\\fscy105)}}",
                        style.highlight_color.ass_tag()
                    )
                } else {
                    format!("{{\\c{}}}", style.highlight_color.ass_tag())
                };
                for (i, _) in words.iter().enumerate() {
                    let start = if i == 0 {
                        cue.start_ms
                    } else {
                        words[i].start_ms
                    };
                    let end = words.get(i + 1).map(|n| n.start_ms).unwrap_or(cue.end_ms);
                    if end <= start {
                        continue;
                    }
                    let mut idx = 0;
                    let text = cue
                        .lines
                        .iter()
                        .map(|l| {
                            l.iter()
                                .map(|w| {
                                    let s = if idx == i {
                                        format!("{open}{}{{\\r}}", word_text(w))
                                    } else {
                                        word_text(w)
                                    };
                                    idx += 1;
                                    s
                                })
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .collect::<Vec<_>>()
                        .join("\\N");
                    dialogue(&mut out, start, end, &text);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Segment;

    fn w(text: &str, a: u64, b: u64) -> Word {
        Word {
            start_ms: a,
            end_ms: b,
            text: text.into(),
            prob: 1.0,
        }
    }

    fn sample() -> Transcript {
        Transcript {
            language: "de".into(),
            segments: vec![
                Segment {
                    start_ms: 0,
                    end_ms: 1500,
                    text: "Hallo Welt, wie geht's?".into(),
                    words: vec![
                        w("Hallo", 100, 400),
                        w("Welt,", 450, 800),
                        w("wie", 900, 1100),
                        w("geht's?", 1100, 1500),
                    ],
                },
                Segment {
                    start_ms: 3_661_000,
                    end_ms: 3_662_250,
                    text: "Tschüss <3 & so".into(),
                    words: vec![],
                },
            ],
        }
    }

    #[test]
    fn time_formats() {
        assert_eq!(format_srt_time(3_723_045), "01:02:03,045");
        assert_eq!(format_vtt_time(3_723_045), "01:02:03.045");
        assert_eq!(format_ass_time(3_723_045), "1:02:03.04");
    }

    #[test]
    fn srt_golden() {
        let opts = CueOptions {
            max_chars_per_line: 12,
            max_lines: 1,
            ..Default::default()
        };
        assert_eq!(
            to_srt(&sample(), &opts),
            "1\n00:00:00,100 --> 00:00:00,800\nHallo Welt,\n\n\
             2\n00:00:00,900 --> 00:00:01,500\nwie geht's?\n\n\
             3\n01:01:01,000 --> 01:01:02,041\nTschüss <3 &\n\n\
             4\n01:01:02,041 --> 01:01:02,341\nso\n\n"
        );
    }

    #[test]
    fn vtt_golden() {
        let out = to_vtt(&sample(), &CueOptions::default());
        assert_eq!(
            out,
            "WEBVTT\n\n\
             00:00:00.100 --> 00:00:01.500\nHallo Welt, wie geht's?\n\n\
             01:01:01.000 --> 01:01:02.250\nTschüss &lt;3 &amp; so\n\n"
        );
    }

    #[test]
    fn two_line_wrapping() {
        let opts = CueOptions {
            max_chars_per_line: 11,
            max_lines: 2,
            ..Default::default()
        };
        let cues = build_cues(&sample(), &opts);
        assert_eq!(cues[0].text("|"), "Hallo Welt,|wie geht's?");
    }

    #[test]
    fn long_gap_splits_cue() {
        let t = Transcript {
            language: "de".into(),
            segments: vec![Segment {
                start_ms: 0,
                end_ms: 5000,
                text: "a b".into(),
                words: vec![w("a", 0, 200), w("b", 3000, 3200)],
            }],
        };
        let cues = build_cues(&t, &CueOptions::default());
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].start_ms, cues[0].end_ms), (0, 300));
    }

    fn one_cue() -> Transcript {
        Transcript {
            language: "de".into(),
            segments: vec![Segment {
                start_ms: 0,
                end_ms: 1000,
                text: "Hallo {Welt}".into(),
                words: vec![w("Hallo", 100, 400), w("{Welt}", 500, 1000)],
            }],
        }
    }

    const HEADER: &str = "[Script Info]\n; Generated by Fanout\nScriptType: v4.00+\nPlayResX: 1080\nPlayResY: 1920\nWrapStyle: 2\nScaledBorderAndShadow: yes\nYCbCr Matrix: None\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Arial,72,&H00FFFFFF,&H0000D4FF,&H00000000,&H7F000000,-1,0,0,0,100,100,0,0,1,4,0,2,60,60,220,1\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n";

    #[test]
    fn ass_static_golden() {
        let style = SubtitleStyle {
            uppercase: true,
            ..Default::default()
        };
        assert_eq!(
            to_ass(&one_cue(), &style, 1080, 1920),
            format!("{HEADER}Dialogue: 0,0:00:00.10,0:00:01.00,Default,,0,0,0,,HALLO (WELT)\n")
        );
    }

    #[test]
    fn ass_karaoke_golden() {
        let style = SubtitleStyle {
            karaoke: KaraokeMode::Karaoke,
            ..Default::default()
        };
        let out = to_ass(&one_cue(), &style, 1080, 1920);
        assert_eq!(
            out.strip_prefix(HEADER).unwrap(),
            "Dialogue: 0,0:00:00.10,0:00:01.00,Default,,0,0,0,,{\\1c&H00D4FF&\\2c&HFFFFFF&}{\\k40}Hallo {\\k50}(Welt)\n"
        );
    }

    #[test]
    fn ass_word_highlight_golden() {
        let style = SubtitleStyle {
            karaoke: KaraokeMode::WordHighlight,
            ..Default::default()
        };
        let out = to_ass(&one_cue(), &style, 1080, 1920);
        assert_eq!(
            out.strip_prefix(HEADER).unwrap(),
            "Dialogue: 0,0:00:00.10,0:00:00.50,Default,,0,0,0,,{\\c&H00D4FF&}Hallo{\\r} (Welt)\n\
             Dialogue: 0,0:00:00.50,0:00:01.00,Default,,0,0,0,,Hallo {\\c&H00D4FF&}(Welt){\\r}\n"
        );
    }

    #[test]
    fn ass_background_box_uses_border_style_3() {
        let style = SubtitleStyle {
            background_box: true,
            back_color: Color::rgba(0, 0, 0, 160),
            outline_width: 12.0,
            ..Default::default()
        };
        let out = to_ass(&one_cue(), &style, 1080, 1920);
        // Box colour goes into OutlineColour (and BackColour), padding into Outline.
        assert!(
            out.contains(",&H5F000000,&H5F000000,-1,0,0,0,100,100,0,0,3,12,0,2,"),
            "{out}"
        );
    }

    #[test]
    fn ass_word_pop_and_position() {
        let style = SubtitleStyle {
            karaoke: KaraokeMode::WordPop,
            position: Position::Top,
            margin: 90,
            ..Default::default()
        };
        let out = to_ass(&one_cue(), &style, 1080, 1920);
        assert!(out.contains(",1,4,0,8,60,60,90,1\n"));
        assert!(out.contains(
            "{\\c&H00D4FF&\\fscx120\\fscy120\\t(0,120,\\fscx105\\fscy105)}Hallo{\\r} (Welt)"
        ));
    }

    #[test]
    fn ass_injection_is_neutralised() {
        let style = SubtitleStyle {
            font_family:
                "Evil,Font\r\n[Events]\nDialogue: 0,0:00:00.00,9:00:00.00,Default,,0,0,0,,pwn"
                    .into(),
            outline_width: f32::NAN,
            ..Default::default()
        };
        let t = Transcript {
            language: "de".into(),
            segments: vec![Segment {
                start_ms: 0,
                end_ms: 1000,
                text: String::new(),
                words: vec![
                    w("{\\pos(0,0)\\fs200}Hi", 0, 500),
                    w("a\r\nDialogue:\u{7}x", 500, 1000),
                ],
            }],
        };
        let out = to_ass(&t, &style, 1080, 1920);
        assert_eq!(out.matches("[Events]").count(), 1, "{out}");
        assert_eq!(out.matches("Dialogue:").count(), 2, "{out}");
        assert!(out.contains(
            "Style: Default,Evil Font Events Dialogue 0 00000.00 90000.00 Default 0 0 0 pwn,72,"
        ));
        assert!(out.contains(",-1,0,0,0,100,100,0,0,1,0,0,2,"));
        let line = out.lines().find(|l| l.starts_with("Dialogue:")).unwrap();
        assert!(
            line.ends_with(",,(\u{FF3C}pos(0,0)\u{FF3C}fs200)Hi\\Na\\NDialogue:x"),
            "{line}"
        );
        assert!(!line.contains('{') && !line.contains('\u{7}'));
    }

    #[test]
    fn colour_roundtrip() {
        let c = Color::parse("#11223380").unwrap();
        assert_eq!(c, Color::rgba(0x11, 0x22, 0x33, 0x80));
        assert_eq!(c.to_hex(), "#11223380");
        assert_eq!(c.ass_style(), "&H7F332211");
        assert_eq!(Color::parse("#fff"), None);
        let style: SubtitleStyle =
            serde_json::from_str(r##"{"highlight_color":"#00FF00","karaoke":"word_pop"}"##)
                .unwrap();
        assert_eq!(style.highlight_color, Color::rgb(0, 255, 0));
        assert_eq!(style.karaoke, KaraokeMode::WordPop);
        assert_eq!(style.font_size, 72);
    }
}
