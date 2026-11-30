//! Compact line-based text form of the song format. It maps 1:1 onto the JSON model, so anything
//! expressible in JSON is expressible here and `Song → text → Song` round-trips exactly.
//!
//! ```text
//! song bpm=132 key=A scale=minor seed=7 title="Dark Drive"
//! section intro 8
//! section drop 16
//! arrange intro drop
//! track kick kick tune=48 decay=0.5
//!   pattern main steps="x...x...x...x..."
//! track bass synth preset=acid cutoff=0.3 sidechain=0.5
//!   pattern main notes="1 1 . 1! 3 . 1^ 5,"
//!   play intro=- *=main
//!   auto cutoff section=drop curve=exp points=0:0.25,16:0.6
//! ```

use serde_json::{Map, Value, json};

use crate::error::{Error, Result};
use crate::song::Song;

/// Keys whose values are always strings, even if they look like numbers.
const STRING_KEYS: &[&str] = &[
    "note",
    "steps",
    "notes",
    "lib",
    "title",
    "key",
    "time",
    "delay_time",
];
/// Track-level keys on a `track` line (everything else belongs to the instrument).
const TRACK_KEYS: &[&str] = &["gain", "pan", "mute", "reverb", "delay", "sidechain"];

#[derive(Debug)]
struct Tok {
    key: Option<String>,
    val: String,
    quoted: bool,
}

fn tokenize(line: &str, lineno: usize) -> Result<Vec<Tok>> {
    let err = |m: &str| Error::Parse(format!("line {lineno}: {m}"));
    let mut out = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_whitespace() {
            i += 1;
            continue;
        }
        let mut key = None;
        let mut word = String::new();
        let mut quoted = false;
        loop {
            if i >= chars.len() || chars[i].is_whitespace() {
                break;
            }
            let c = chars[i];
            if c == '=' && key.is_none() && !quoted {
                key = Some(std::mem::take(&mut word));
                i += 1;
                continue;
            }
            if c == '"' && word.is_empty() && !quoted {
                quoted = true;
                i += 1;
                loop {
                    let Some(&c) = chars.get(i) else {
                        return Err(err("unterminated string"));
                    };
                    i += 1;
                    match c {
                        '"' => break,
                        '\\' => {
                            let e = *chars.get(i).ok_or_else(|| err("bad escape"))?;
                            i += 1;
                            word.push(match e {
                                'n' => '\n',
                                't' => '\t',
                                other => other,
                            });
                        }
                        other => word.push(other),
                    }
                }
                continue;
            }
            word.push(c);
            i += 1;
        }
        out.push(Tok {
            key,
            val: word,
            quoted,
        });
    }
    Ok(out)
}

fn scalar(key: &str, t: &Tok) -> Value {
    if t.quoted || STRING_KEYS.contains(&key) {
        return Value::String(t.val.clone());
    }
    match t.val.as_str() {
        "true" => return Value::Bool(true),
        "false" => return Value::Bool(false),
        _ => {}
    }
    if let Ok(i) = t.val.parse::<i64>() {
        return json!(i);
    }
    if let Ok(u) = t.val.parse::<u64>() {
        return json!(u);
    }
    if let Ok(f) = t.val.parse::<f64>()
        && f.is_finite()
    {
        return json!(f);
    }
    Value::String(t.val.clone())
}

fn parse_f(s: &str, lineno: usize) -> Result<f64> {
    s.trim()
        .parse::<f64>()
        .map_err(|_| Error::Parse(format!("line {lineno}: `{s}` is not a number")))
}

/// Parse the text form into a song (validated).
pub fn parse(src: &str) -> Result<Song> {
    let mut song = Map::new();
    let mut sections = Vec::new();
    let mut arrangement: Vec<Value> = Vec::new();
    let mut tracks: Vec<Map<String, Value>> = Vec::new();
    let mut master = Map::new();
    for (idx, raw) in src.lines().enumerate() {
        let lineno = idx + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let toks = tokenize(line, lineno)?;
        let err = |m: String| Error::Parse(format!("line {lineno}: {m}"));
        let head = toks[0].val.as_str();
        let pos: Vec<&Tok> = toks[1..].iter().filter(|t| t.key.is_none()).collect();
        let kv: Vec<&Tok> = toks[1..].iter().filter(|t| t.key.is_some()).collect();
        let put_kv = |obj: &mut Map<String, Value>, kv: &[&Tok]| {
            for t in kv {
                let k = t.key.as_deref().expect("kv");
                obj.insert(k.to_string(), scalar(k, t));
            }
        };
        let cur_track = |tracks: &mut Vec<Map<String, Value>>| -> Result<usize> {
            if tracks.is_empty() {
                Err(Error::Parse(format!(
                    "line {lineno}: `{head}` before any `track`"
                )))
            } else {
                Ok(tracks.len() - 1)
            }
        };
        match head {
            "song" => put_kv(&mut song, &kv),
            "master" => put_kv(&mut master, &kv),
            "section" => {
                let (name, kind, bars) = match pos.as_slice() {
                    [k, b] => (None, &k.val, &b.val),
                    [n, k, b] => (Some(&n.val), &k.val, &b.val),
                    _ => return Err(err("expected `section [name] kind bars`".into())),
                };
                let bars: u64 = bars
                    .parse()
                    .map_err(|_| err(format!("bad bar count `{bars}`")))?;
                let mut o = Map::new();
                if let Some(n) = name {
                    o.insert("name".into(), json!(n));
                }
                o.insert("kind".into(), json!(kind));
                o.insert("bars".into(), json!(bars));
                sections.push(Value::Object(o));
            }
            "arrange" => arrangement.extend(pos.iter().map(|t| json!(t.val))),
            "track" => {
                let [name, ty, ..] = pos.as_slice() else {
                    return Err(err("expected `track name type ...`".into()));
                };
                let mut t = Map::new();
                let mut inst = Map::new();
                inst.insert("type".into(), json!(ty.val));
                t.insert("name".into(), json!(name.val));
                for k in &kv {
                    let key = k.key.as_deref().expect("kv");
                    if TRACK_KEYS.contains(&key) {
                        t.insert(key.into(), scalar(key, k));
                    } else {
                        inst.insert(key.into(), scalar(key, k));
                    }
                }
                t.insert("instrument".into(), Value::Object(inst));
                t.insert("patterns".into(), Value::Object(Map::new()));
                tracks.push(t);
            }
            "pattern" => {
                let ti = cur_track(&mut tracks)?;
                let [name] = pos.as_slice() else {
                    return Err(err("expected `pattern name key=value ...`".into()));
                };
                let mut p = Map::new();
                put_kv(&mut p, &kv);
                tracks[ti]["patterns"]
                    .as_object_mut()
                    .expect("patterns map")
                    .insert(name.val.clone(), Value::Object(p));
            }
            "play" => {
                let ti = cur_track(&mut tracks)?;
                let play = tracks[ti]
                    .entry("play")
                    .or_insert_with(|| Value::Object(Map::new()))
                    .as_object_mut()
                    .expect("play map");
                for t in &kv {
                    let names: Vec<&str> = t.val.split(',').map(str::trim).collect();
                    let v = if names.len() == 1 {
                        json!(names[0])
                    } else {
                        json!(names)
                    };
                    play.insert(t.key.clone().expect("kv"), v);
                }
                if !pos.is_empty() {
                    return Err(err("`play` takes section=pattern pairs".into()));
                }
            }
            "auto" => {
                let ti = cur_track(&mut tracks)?;
                let [param] = pos.as_slice() else {
                    return Err(err("expected `auto param key=value ...`".into()));
                };
                let mut a = Map::new();
                a.insert("param".into(), json!(param.val));
                for t in &kv {
                    let key = t.key.as_deref().expect("kv");
                    match key {
                        "points" => {
                            let mut pts = Vec::new();
                            for p in t.val.split(',').filter(|s| !s.trim().is_empty()) {
                                let (x, y) = p
                                    .split_once(':')
                                    .ok_or_else(|| err(format!("point `{p}` must be bar:value")))?;
                                pts.push(json!([parse_f(x, lineno)?, parse_f(y, lineno)?]));
                            }
                            a.insert("points".into(), Value::Array(pts));
                        }
                        "lfo" => {
                            let parts: Vec<&str> = t.val.split(':').collect();
                            if !(3..=4).contains(&parts.len()) {
                                return Err(err("lfo must be period:min:max[:shape]".into()));
                            }
                            let mut l = Map::new();
                            l.insert("period".into(), json!(parse_f(parts[0], lineno)?));
                            l.insert("min".into(), json!(parse_f(parts[1], lineno)?));
                            l.insert("max".into(), json!(parse_f(parts[2], lineno)?));
                            if let Some(s) = parts.get(3) {
                                l.insert("shape".into(), json!(s));
                            }
                            a.insert("lfo".into(), Value::Object(l));
                        }
                        _ => {
                            a.insert(key.into(), scalar(key, t));
                        }
                    }
                }
                tracks[ti]
                    .entry("automation")
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .expect("automation list")
                    .push(Value::Object(a));
            }
            "fx" => {
                let ti = cur_track(&mut tracks)?;
                let [ty] = pos.as_slice() else {
                    return Err(err("expected `fx type key=value ...`".into()));
                };
                let mut f = Map::new();
                f.insert("type".into(), json!(ty.val));
                put_kv(&mut f, &kv);
                tracks[ti]
                    .entry("fx")
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .expect("fx list")
                    .push(Value::Object(f));
            }
            other => {
                return Err(err(format!(
                    "unknown line type `{other}` (song section arrange master track pattern play auto fx)"
                )));
            }
        }
    }
    song.insert("sections".into(), Value::Array(sections));
    if !arrangement.is_empty() {
        song.insert("arrangement".into(), Value::Array(arrangement));
    }
    song.insert(
        "tracks".into(),
        Value::Array(tracks.into_iter().map(Value::Object).collect()),
    );
    if !master.is_empty() {
        song.insert("master".into(), Value::Object(master));
    }
    let song: Song =
        serde_json::from_value(Value::Object(song)).map_err(|e| Error::Parse(e.to_string()))?;
    song.validate()?;
    Ok(song)
}

fn fmt_num(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    let f = n.as_f64().unwrap_or(0.0);
    let s = f as f32;
    if s as f64 == f {
        format!("{s}")
    } else {
        format!("{f}")
    }
}

fn is_bare(key: &str, s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_#-.'/:+!^?@,".contains(c))
        && (STRING_KEYS.contains(&key)
            || (s.parse::<f64>().is_err() && s != "true" && s != "false"))
}

fn fmt_val(key: &str, v: &Value) -> String {
    match v {
        Value::Number(n) => fmt_num(n),
        Value::Bool(b) => b.to_string(),
        Value::String(s) if is_bare(key, s) => s.clone(),
        Value::String(s) => {
            let mut o = String::from("\"");
            for c in s.chars() {
                match c {
                    '"' => o.push_str("\\\""),
                    '\\' => o.push_str("\\\\"),
                    '\n' => o.push_str("\\n"),
                    '\t' => o.push_str("\\t"),
                    c => o.push(c),
                }
            }
            o.push('"');
            o
        }
        other => other.to_string(),
    }
}

fn kvs(obj: &Map<String, Value>, skip: &[&str]) -> String {
    let mut s = String::new();
    for (k, v) in obj {
        if skip.contains(&k.as_str()) || v.is_null() {
            continue;
        }
        s.push(' ');
        s.push_str(k);
        s.push('=');
        s.push_str(&fmt_val(k, v));
    }
    s
}

fn word(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.#".contains(c))
    {
        s.to_string()
    } else {
        fmt_val("", &Value::String(format!("{s}\u{0}"))).replace('\u{0}', "")
    }
}

/// Print a song in the text form.
pub fn print(song: &Song) -> String {
    let v = serde_json::to_value(song).expect("song serializes");
    let mut out = String::new();
    let o = v.as_object().expect("object");
    let mut head = Map::new();
    for k in ["title", "bpm", "swing", "key", "scale", "seed"] {
        if let Some(x) = o.get(k) {
            head.insert(k.into(), x.clone());
        }
    }
    if song.version != crate::song::FORMAT_VERSION {
        head.insert("version".into(), json!(song.version));
    }
    out.push_str(&format!("song{}\n", kvs(&head, &[])));
    for s in &song.sections {
        if s.name.is_empty() {
            out.push_str(&format!("section {} {}\n", s.kind.as_str(), s.bars));
        } else {
            out.push_str(&format!(
                "section {} {} {}\n",
                word(&s.name),
                s.kind.as_str(),
                s.bars
            ));
        }
    }
    if !song.arrangement.is_empty() {
        let a: Vec<String> = song.arrangement.iter().map(|x| word(x)).collect();
        out.push_str(&format!("arrange {}\n", a.join(" ")));
    }
    if let Some(m) = o.get("master").and_then(Value::as_object) {
        out.push_str(&format!("master{}\n", kvs(m, &[])));
    }
    for t in o["tracks"].as_array().expect("tracks") {
        let t = t.as_object().expect("track");
        let inst = t["instrument"].as_object().expect("instrument");
        let ty = inst["type"].as_str().unwrap_or("synth");
        let mut track_kv = Map::new();
        for k in TRACK_KEYS {
            if let Some(x) = t.get(*k) {
                track_kv.insert((*k).into(), x.clone());
            }
        }
        out.push_str(&format!(
            "\ntrack {} {}{}{}\n",
            word(t["name"].as_str().unwrap_or("")),
            ty,
            kvs(inst, &["type"]),
            kvs(&track_kv, &[])
        ));
        if let Some(fx) = t.get("fx").and_then(Value::as_array) {
            for f in fx {
                let f = f.as_object().expect("fx");
                out.push_str(&format!(
                    "  fx {}{}\n",
                    f["type"].as_str().unwrap_or(""),
                    kvs(f, &["type"])
                ));
            }
        }
        for (name, p) in t["patterns"].as_object().expect("patterns") {
            out.push_str(&format!(
                "  pattern {}{}\n",
                word(name),
                kvs(p.as_object().expect("pattern"), &[])
            ));
        }
        if let Some(play) = t.get("play").and_then(Value::as_object) {
            let mut s = String::from("  play");
            for (k, v) in play {
                let val = match v {
                    Value::Array(a) => a
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(","),
                    Value::String(x) => x.clone(),
                    _ => String::new(),
                };
                s.push_str(&format!(" {k}={val}"));
            }
            out.push_str(&s);
            out.push('\n');
        }
        if let Some(auto) = t.get("automation").and_then(Value::as_array) {
            for a in auto {
                let a = a.as_object().expect("automation");
                let mut s = format!("  auto {}", a["param"].as_str().unwrap_or(""));
                s.push_str(&kvs(a, &["param", "points", "lfo"]));
                if let Some(pts) = a.get("points").and_then(Value::as_array) {
                    let p: Vec<String> = pts
                        .iter()
                        .map(|p| {
                            let p = p.as_array().expect("pair");
                            format!("{}:{}", fmt_val("", &p[0]), fmt_val("", &p[1]))
                        })
                        .collect();
                    s.push_str(&format!(" points={}", p.join(",")));
                }
                if let Some(l) = a.get("lfo").and_then(Value::as_object) {
                    s.push_str(&format!(
                        " lfo={}:{}:{}:{}",
                        fmt_val("", &l["period"]),
                        fmt_val("", &l["min"]),
                        fmt_val("", &l["max"]),
                        l.get("shape").and_then(Value::as_str).unwrap_or("sine")
                    ));
                }
                out.push_str(&s);
                out.push('\n');
            }
        }
    }
    out
}

impl Song {
    /// Parse the compact text form.
    pub fn from_text(s: &str) -> Result<Song> {
        parse(s)
    }

    /// Print the compact text form.
    pub fn to_text(&self) -> String {
        print(self)
    }

    /// Parse JSON (if it starts with `{`) or the text form.
    pub fn parse(s: &str) -> Result<Song> {
        if s.trim_start().starts_with('{') {
            Song::from_json(s)
        } else {
            Song::from_text(s)
        }
    }
}
