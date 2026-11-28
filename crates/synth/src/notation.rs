//! Pattern mini-notation: step strings (`x...X..o`) and note sequences (`a1 . [c2 e2] _ <g2 f2>`).
//!
//! Both parse into the same small tree ([`Node`]) which is then evaluated per loop cycle into flat
//! events (alternations `<a b>` pick a different child every cycle).

use crate::error::{Error, Result};
use crate::theory::{self, Scale};

/// A pitch as written in a pattern, resolved later against key/scale/octave.
#[derive(Debug, Clone, PartialEq)]
pub enum PitchSpec {
    /// Absolute MIDI note (`c3`, `eb2`).
    Midi(i32),
    /// Scale degree, 1-based, with accidental (semitones) and octave shift.
    Degree { degree: i32, acc: i32, shift: i32 },
    /// Chord built on a root with a fixed quality (`c3:min7`, `1:maj`).
    Chord {
        root: Box<PitchSpec>,
        quality: &'static [i32],
    },
    /// Diatonic chord on a scale degree (`2:tri`, `5:sev`).
    Diatonic {
        degree: i32,
        shift: i32,
        size: usize,
    },
}

/// Context needed to turn pitch specs into MIDI notes.
#[derive(Debug, Clone, Copy)]
pub struct PitchEnv {
    pub root_pc: i32,
    pub scale: Scale,
    pub octave: i32,
}

impl PitchSpec {
    pub fn resolve(&self, env: &PitchEnv, out: &mut Vec<i32>) {
        let base = theory::note_in_octave(env.root_pc, env.octave);
        match self {
            PitchSpec::Midi(n) => out.push(*n),
            PitchSpec::Degree { degree, acc, shift } => {
                out.push(base + env.scale.degree_offset(*degree) + acc + 12 * shift)
            }
            PitchSpec::Chord { root, quality } => {
                let mut r = Vec::new();
                root.resolve(env, &mut r);
                if let Some(&r0) = r.first() {
                    out.extend(quality.iter().map(|i| r0 + i));
                }
            }
            PitchSpec::Diatonic {
                degree,
                shift,
                size,
            } => {
                for k in 0..*size {
                    out.push(base + env.scale.degree_offset(degree + 2 * k as i32) + 12 * shift);
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// Empty for step-string hits (the pattern's default note is used).
    pub pitches: Vec<PitchSpec>,
    pub vel: Option<f32>,
    pub accent: bool,
    pub slide: bool,
    pub prob: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Rest,
    /// Extend the previous note by this slot.
    Tie,
    Hit(Hit),
    /// Subdivide one slot evenly among the children.
    Group(Vec<Node>),
    /// One child per cycle, in turn.
    Alt(Vec<Node>),
}

/// A flat event produced by evaluating a pattern for one cycle. Times are in steps.
#[derive(Debug, Clone, PartialEq)]
pub struct RawEvent {
    pub start: f64,
    pub dur: f64,
    pub hit: Hit,
}

/// Evaluate top-level nodes (one step each) for the given cycle.
pub fn evaluate(nodes: &[Node], cycle: usize) -> Vec<RawEvent> {
    let mut out: Vec<RawEvent> = Vec::new();
    let mut last_end: Option<f64> = None;
    for (i, n) in nodes.iter().enumerate() {
        eval_node(n, i as f64, 1.0, cycle, &mut out, &mut last_end);
    }
    out
}

fn eval_node(
    node: &Node,
    start: f64,
    dur: f64,
    cycle: usize,
    out: &mut Vec<RawEvent>,
    last_end: &mut Option<f64>,
) {
    match node {
        Node::Rest => *last_end = None,
        Node::Tie => {
            if let (Some(end), Some(ev)) = (*last_end, out.last_mut())
                && (end - start).abs() < 1e-9
            {
                ev.dur += dur;
                *last_end = Some(start + dur);
            }
        }
        Node::Hit(h) => {
            out.push(RawEvent {
                start,
                dur,
                hit: h.clone(),
            });
            *last_end = Some(start + dur);
        }
        Node::Group(children) => {
            if children.is_empty() {
                *last_end = None;
                return;
            }
            let d = dur / children.len() as f64;
            for (i, c) in children.iter().enumerate() {
                eval_node(c, start + i as f64 * d, d, cycle, out, last_end);
            }
        }
        Node::Alt(children) => {
            if children.is_empty() {
                *last_end = None;
                return;
            }
            let c = &children[cycle % children.len()];
            eval_node(c, start, dur, cycle / children.len().max(1), out, last_end);
        }
    }
}

/// Whether evaluation differs between cycles (contains alternations).
pub fn has_alternation(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| match n {
        Node::Alt(_) => true,
        Node::Group(c) => has_alternation(c),
        _ => false,
    })
}

// ---------------------------------------------------------------------------------------------
// Step strings
// ---------------------------------------------------------------------------------------------

/// Parse a step string: `x` hit, `X` accent, `o` ghost, `1`-`9` velocity, `?` 50 % hit,
/// `_` hold, `.` `-` `~` rest, `|` and spaces ignored, `e(k,n[,rot])` Euclidean rhythm.
pub fn parse_steps(s: &str) -> Result<Vec<Node>> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\t' | '\n' | '|' => {}
            '.' | '-' | '~' => out.push(Node::Rest),
            '_' => out.push(Node::Tie),
            'x' => out.push(step_hit(None, false, None)),
            'X' => out.push(step_hit(Some(1.0), true, None)),
            'o' => out.push(step_hit(Some(0.45), false, None)),
            '?' => out.push(step_hit(None, false, Some(0.5))),
            '1'..='9' => out.push(step_hit(
                Some(c as u8 as f32 - b'0' as f32).map(|v| v / 10.0),
                false,
                None,
            )),
            'e' if chars.get(i + 1) == Some(&'(') => {
                let close = chars[i..]
                    .iter()
                    .position(|&c| c == ')')
                    .map(|p| p + i)
                    .ok_or_else(|| Error::notation(s, "unclosed `e(`"))?;
                let inner: String = chars[i + 2..close].iter().collect();
                out.extend(euclid(&inner)?);
                i = close;
            }
            other => {
                return Err(Error::notation(
                    other.to_string(),
                    "unknown step character (use x X o 1-9 ? _ . - | or e(k,n))",
                ));
            }
        }
        i += 1;
    }
    if out.is_empty() {
        return Err(Error::notation(s, "empty step pattern"));
    }
    Ok(out)
}

fn step_hit(vel: Option<f32>, accent: bool, prob: Option<f32>) -> Node {
    Node::Hit(Hit {
        pitches: Vec::new(),
        vel,
        accent,
        slide: false,
        prob,
    })
}

fn euclid(args: &str) -> Result<Vec<Node>> {
    let nums: Vec<i64> = args
        .split(',')
        .map(|p| p.trim().parse::<i64>())
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| Error::notation(format!("e({args})"), "expected e(hits,steps[,rotation])"))?;
    let (k, n, r) = match nums.as_slice() {
        [k, n] => (*k, *n, 0),
        [k, n, r] => (*k, *n, *r),
        _ => {
            return Err(Error::notation(
                format!("e({args})"),
                "expected 2 or 3 numbers",
            ));
        }
    };
    if n <= 0 || n > 64 || k < 0 || k > n {
        return Err(Error::notation(
            format!("e({args})"),
            "need 0 <= hits <= steps <= 64",
        ));
    }
    Ok((0..n)
        .map(|i| {
            let j = (i + r).rem_euclid(n);
            if (j * k) % n < k {
                step_hit(None, false, None)
            } else {
                Node::Rest
            }
        })
        .collect())
}

// ---------------------------------------------------------------------------------------------
// Note sequences
// ---------------------------------------------------------------------------------------------

/// Parse a note sequence (see README "Note mini-notation").
pub fn parse_notes(s: &str) -> Result<Vec<Node>> {
    let mut p = NoteParser {
        chars: s.chars().collect(),
        pos: 0,
        src: s,
    };
    let nodes = p.seq(None)?;
    if nodes.is_empty() {
        return Err(Error::notation(s, "empty note pattern"));
    }
    Ok(nodes)
}

struct NoteParser<'a> {
    chars: Vec<char>,
    pos: usize,
    src: &'a str,
}

fn is_struct(c: char) -> bool {
    matches!(c, '[' | ']' | '<' | '>' | '*' | '|') || c.is_whitespace()
}

impl NoteParser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn seq(&mut self, until: Option<char>) -> Result<Vec<Node>> {
        let mut out = Vec::new();
        loop {
            while matches!(self.peek(), Some(c) if c.is_whitespace() || c == '|') {
                self.pos += 1;
            }
            let Some(c) = self.peek() else {
                if let Some(u) = until {
                    return Err(Error::notation(self.src, format!("missing closing `{u}`")));
                }
                return Ok(out);
            };
            let node = match c {
                ']' | '>' => {
                    if Some(c) == until {
                        self.pos += 1;
                        return Ok(out);
                    }
                    return Err(Error::notation(c.to_string(), "unexpected closing bracket"));
                }
                '[' => {
                    self.pos += 1;
                    Node::Group(self.seq(Some(']'))?)
                }
                '<' => {
                    self.pos += 1;
                    Node::Alt(self.seq(Some('>'))?)
                }
                '*' => return Err(Error::notation("*", "`*N` must follow a note or group")),
                _ => {
                    let start = self.pos;
                    while matches!(self.peek(), Some(c) if !is_struct(c)) {
                        self.pos += 1;
                    }
                    let tok: String = self.chars[start..self.pos].iter().collect();
                    match tok.as_str() {
                        "." | "~" | "-" => Node::Rest,
                        "_" => Node::Tie,
                        _ => Node::Hit(parse_hit(&tok)?),
                    }
                }
            };
            let reps = if self.peek() == Some('*') {
                self.pos += 1;
                let start = self.pos;
                while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                    self.pos += 1;
                }
                let n: String = self.chars[start..self.pos].iter().collect();
                let n: usize = n
                    .parse()
                    .map_err(|_| Error::notation(format!("*{n}"), "expected a repeat count"))?;
                if n == 0 || n > 64 {
                    return Err(Error::notation(
                        format!("*{n}"),
                        "repeat count must be 1..64",
                    ));
                }
                n
            } else {
                1
            };
            for _ in 0..reps {
                out.push(node.clone());
            }
        }
    }
}

/// Parse one hit token: pitch atoms joined with `+`, then modifiers `! ^ ?p @v`.
pub fn parse_hit(tok: &str) -> Result<Hit> {
    let mods_at = tok.find(['!', '^', '?', '@']).unwrap_or(tok.len());
    let (pitch_part, mut mods) = tok.split_at(mods_at);
    if pitch_part.is_empty() {
        return Err(Error::notation(tok, "missing note before modifiers"));
    }
    let pitches = pitch_part
        .split('+')
        .map(|a| parse_atom(a).map_err(|m| Error::notation(tok, m)))
        .collect::<Result<Vec<_>>>()?;
    let mut hit = Hit {
        pitches,
        vel: None,
        accent: false,
        slide: false,
        prob: None,
    };
    while let Some(c) = mods.chars().next() {
        mods = &mods[1..];
        match c {
            '!' => hit.accent = true,
            '^' => hit.slide = true,
            '?' | '@' => {
                let end = mods
                    .find(|ch: char| !(ch.is_ascii_digit() || ch == '.'))
                    .unwrap_or(mods.len());
                let num = &mods[..end];
                mods = &mods[end..];
                if c == '?' {
                    let p = if num.is_empty() {
                        0.5
                    } else {
                        num.parse::<f32>()
                            .map_err(|_| Error::notation(tok, "bad probability"))?
                    };
                    hit.prob = Some(p.clamp(0.0, 1.0));
                } else {
                    let v = num
                        .parse::<f32>()
                        .map_err(|_| Error::notation(tok, "`@` needs a velocity like @0.7"))?;
                    hit.vel = Some(v.clamp(0.0, 1.0));
                }
            }
            _ => return Err(Error::notation(tok, format!("unknown modifier `{c}`"))),
        }
    }
    Ok(hit)
}

/// Parse one pitch atom: `c3`, `eb2`, `5`, `3b`, `1'`, `5,`, `c3:min7`, `2:tri`.
pub fn parse_atom(a: &str) -> std::result::Result<PitchSpec, String> {
    let (root, quality) = match a.split_once(':') {
        Some((r, q)) => (r, Some(q)),
        None => (a, None),
    };
    let first = root.chars().next().ok_or("empty note")?;
    let spec = if first.is_ascii_digit() {
        let digits_end = root
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(root.len());
        let degree: i32 = root[..digits_end].parse().map_err(|_| "bad degree")?;
        if degree < 1 {
            return Err("scale degrees start at 1".into());
        }
        let mut acc = 0;
        let mut shift = 0;
        for c in root[digits_end..].chars() {
            match c {
                '#' => acc += 1,
                'b' => acc -= 1,
                '\'' => shift += 1,
                ',' => shift -= 1,
                _ => return Err(format!("unexpected `{c}` after degree (use # b ' ,)")),
            }
        }
        if let Some(q) = quality {
            match q {
                "tri" | "sev" | "9" if acc == 0 => {
                    return Ok(PitchSpec::Diatonic {
                        degree,
                        shift,
                        size: match q {
                            "tri" => 3,
                            "sev" => 4,
                            _ => 5,
                        },
                    });
                }
                "tri" | "sev" | "9" => return Err("diatonic chords take plain degrees".into()),
                _ => {}
            }
        }
        PitchSpec::Degree { degree, acc, shift }
    } else {
        let n = theory::parse_note(root).ok_or_else(|| {
            format!("`{root}` is not a note (use c4 = middle C, eb2, f#3) or a degree (1..7)")
        })?;
        if matches!(quality, Some("tri" | "sev" | "9")) {
            return Err("diatonic chords (`tri`, `sev`) need a degree root like `2:tri`".into());
        }
        PitchSpec::Midi(n)
    };
    match quality {
        None => Ok(spec),
        Some(q) => {
            let iv = theory::chord_intervals(q).ok_or_else(|| {
                format!(
                    "unknown chord `{q}` (maj min dim aug sus2 sus4 5 7 maj7 min7 add9 tri sev ...)"
                )
            })?;
            Ok(PitchSpec::Chord {
                root: Box::new(spec),
                quality: iv,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> PitchEnv {
        PitchEnv {
            root_pc: 9,
            scale: Scale::Minor,
            octave: 2,
        }
    }

    fn pitches(tok: &str) -> Vec<i32> {
        let h = parse_hit(tok).unwrap();
        let mut v = Vec::new();
        for p in &h.pitches {
            p.resolve(&env(), &mut v);
        }
        v
    }

    #[test]
    fn steps_basic() {
        let n = parse_steps("x... X.o. |?_..").unwrap();
        assert_eq!(n.len(), 12);
        let ev = evaluate(&n, 0);
        assert_eq!(ev.len(), 4);
        assert_eq!(ev[3].start, 8.0);
        assert_eq!(ev[3].dur, 2.0);
        assert_eq!(ev[1].hit.vel, Some(1.0));
        assert!(ev[1].hit.accent);
    }

    #[test]
    fn euclid_tresillo() {
        let n = parse_steps("e(3,8)").unwrap();
        let starts: Vec<f64> = evaluate(&n, 0).iter().map(|e| e.start).collect();
        assert_eq!(starts, vec![0.0, 3.0, 6.0]);
    }

    #[test]
    fn notes_groups_ties_alt() {
        let n = parse_notes("a1 . [c2 e2] _ <g2 f2>*2").unwrap();
        assert_eq!(n.len(), 6);
        let ev = evaluate(&n, 0);
        assert_eq!(ev.len(), 5);
        assert_eq!(ev[2].start, 2.5);
        assert_eq!(ev[2].dur, 1.5); // e2 tied over the next step
        let ev1 = evaluate(&n, 1);
        assert_ne!(ev[3].hit, ev1[3].hit);
    }

    #[test]
    fn pitch_atoms() {
        assert_eq!(pitches("1"), vec![45]);
        assert_eq!(pitches("3"), vec![48]);
        assert_eq!(pitches("5,"), vec![40]);
        assert_eq!(pitches("1'"), vec![57]);
        assert_eq!(pitches("1:tri"), vec![45, 48, 52]);
        assert_eq!(pitches("c3:min7"), vec![48, 51, 55, 58]);
        assert_eq!(pitches("a2+c3+e3"), vec![45, 48, 52]);
        let h = parse_hit("a1!^?0.3@0.6").unwrap();
        assert!(h.accent && h.slide);
        assert_eq!(h.prob, Some(0.3));
        assert_eq!(h.vel, Some(0.6));
        assert!(parse_hit("h2").is_err());
        assert!(parse_notes("[a1 c2").is_err());
    }
}
