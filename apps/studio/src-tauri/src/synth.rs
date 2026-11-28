//! Tauri commands for `crates/synth`: style presets, song text (parse / validate with German messages and
//! line/column), rendering music and sound-design stems into the cache, the beat grid and the format docs.
//!
//! Rendering is CPU work and runs on the blocking pool; it reports `engine-progress` events (stage `music`
//! or `sfx`) and stops when `engine_cancel(job_id)` is called. Results are cached per song content in
//! `<cache>/media/synth/`, which the asset protocol serves and the restricted source policy allows.

use std::path::{Path, PathBuf};

use fanout_synth::sequence::beat_grid;
use fanout_synth::{BeatGrid, BitDepth, Error as SynthError, PresetInfo, PresetParams, RenderOptions, SfxMarker, Song, presets};
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::engine::{self, EngineState, PathGate, Reporter, Trust, hash_key};
use crate::error::{AppError, AppResult};

/// Longest song or SFX stem the Studio renders (memory: 48 kHz stereo f32).
pub const MAX_SECONDS: f64 = 600.0;
/// Largest song text accepted from the UI or an agent.
pub const MAX_TEXT_BYTES: usize = 256 * 1024;
const MAX_SFX_MARKERS: usize = 2000;
/// Bumped when the render output for the same song changes (invalidates the cache).
const CACHE_VERSION: &[u8] = b"synth-v1";

// ---------------------------------------------------------------------------------------------------------
// Problems (German, with position)
// ---------------------------------------------------------------------------------------------------------

/// One problem in a song text. `line`/`column` are 1-based and refer to the text the user typed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Problem {
    pub line: Option<usize>,
    pub column: Option<usize>,
    /// German message for the user.
    pub message: String,
    /// Original (English) engine message for tooltips and agents.
    pub detail: String,
}

/// Text between the first pair of backticks after `after` (engine messages quote names as `name`).
fn quoted_after<'a>(s: &'a str, after: &str) -> Option<&'a str> {
    let start = s.find(after)? + after.len();
    let rest = &s[start..];
    let open = rest.find('`')? + 1;
    let close = rest[open..].find('`')?;
    Some(&rest[open..open + close])
}

fn first_quoted(s: &str) -> Option<&str> {
    quoted_after(s, "")
}

/// `line N: rest` → (N, rest).
fn split_line_prefix(s: &str) -> Option<(usize, &str)> {
    let rest = s.strip_prefix("line ")?;
    let colon = rest.find(':')?;
    let n = rest[..colon].trim().parse().ok()?;
    Some((n, rest[colon + 1..].trim_start()))
}

/// serde_json appends ` at line L column C`.
fn split_json_position(s: &str) -> (Option<(usize, usize)>, &str) {
    if let Some(i) = s.rfind(" at line ") {
        let tail = &s[i + " at line ".len()..];
        let mut parts = tail.split(" column ");
        if let (Some(l), Some(c)) = (parts.next(), parts.next())
            && let (Ok(l), Ok(c)) = (l.trim().parse(), c.trim().parse())
        {
            return (Some((l, c)), &s[..i]);
        }
    }
    (None, s)
}

/// German wording for the parser/validator message `m` (without position).
fn german(m: &str) -> String {
    let q = first_quoted(m).unwrap_or("");
    let rules: &[(&str, &dyn Fn() -> String)] = &[
        ("unterminated string", &|| "Ein Anführungszeichen wird nicht geschlossen.".into()),
        ("bad escape", &|| "Ungültiges Zeichen nach „\\“.".into()),
        ("is not a number", &|| format!("„{q}“ ist keine Zahl.")),
        ("before any `track`", &|| format!("„{q}“ muss unter einer „track“-Zeile stehen.")),
        ("unknown line type", &|| format!("Unbekannte Zeile „{q}“. Erlaubt sind: song, section, arrange, master, track, pattern, play, auto, fx.")),
        ("expected `section", &|| "So sieht eine Abschnitt-Zeile aus: section [name] art takte (z. B. „section drop 8“).".into()),
        ("bad bar count", &|| format!("„{q}“ ist keine gültige Anzahl Takte.")),
        ("expected `track", &|| "So sieht eine Spur aus: track name instrument … (z. B. „track kick kick gain=-3“).".into()),
        ("expected `pattern", &|| "So sieht ein Muster aus: pattern name steps=\"…\" oder notes=\"…\" oder lib=….".into()),
        ("`play` takes", &|| "„play“ erwartet Paare wie drop=main oder intro=-.".into()),
        ("expected `auto", &|| "So sieht eine Automation aus: auto parameter points=0:0.2,8:0.9.".into()),
        ("must be bar:value", &|| format!("Der Punkt „{q}“ muss die Form takt:wert haben.")),
        ("lfo must be", &|| "„lfo“ hat die Form periode:min:max[:form].".into()),
        ("expected `fx", &|| "So sieht ein Effekt aus: fx typ feld=wert ….".into()),
        ("unsupported version", &|| "Diese Formatversion wird nicht unterstützt (erwartet: 1).".into()),
        ("out of range 20..400", &|| "Das Tempo muss zwischen 20 und 400 BPM liegen.".into()),
        ("swing must be", &|| "„swing“ muss zwischen 0 und 1 liegen.".into()),
        ("invalid key", &|| format!("„{q}“ ist keine Tonart (z. B. C, F#, Eb).")),
        ("song has no sections", &|| "Das Stück braucht mindestens einen Abschnitt („section“).".into()),
        ("must have 1..512 bars", &|| format!("Der Abschnitt „{q}“ muss 1 bis 512 Takte lang sein.")),
        ("duplicate section name", &|| format!("Der Abschnitt „{q}“ ist doppelt.")),
        ("longer than 2048 bars", &|| "Das Stück ist zu lang (höchstens 2048 Takte).".into()),
        ("duplicate track name", &|| format!("Die Spur „{q}“ gibt es doppelt.")),
        ("has no patterns", &|| format!("Die Spur „{q}“ hat kein Muster („pattern“).")),
        ("references unknown pattern", &|| {
            let p = quoted_after(m, "unknown pattern").unwrap_or("");
            format!("Spur „{q}“: das Muster „{p}“ gibt es nicht.")
        }),
        ("references unknown section", &|| format!("Der Abschnitt „{q}“ in „arrange“ gibt es nicht.")),
        ("needs points or lfo", &|| format!("Spur „{q}“: eine Automation braucht „points“ oder „lfo“.")),
        ("notation error", &|| {
            let tok = quoted_after(m, "notation error at").unwrap_or("");
            let why = m.rsplit(": ").next().unwrap_or("");
            format!("Muster nicht lesbar bei „{tok}“: {}", german_notation(why))
        }),
        ("unknown library pattern", &|| format!("Das Bibliotheks-Muster „{q}“ gibt es nicht.")),
        ("unknown preset", &|| format!("Den Stil „{q}“ gibt es nicht.")),
        ("unknown variant", &|| {
            let expected = m.split("expected ").nth(1).unwrap_or("").replace('`', "");
            format!("„{q}“ ist hier nicht erlaubt. Möglich: {expected}.")
        }),
        ("unknown field", &|| format!("Das Feld „{q}“ gibt es hier nicht.")),
        ("missing field", &|| format!("Es fehlt die Angabe „{q}“.")),
        ("invalid type", &|| "Ein Wert hat den falschen Typ (Zahl, Text oder Liste).".into()),
        ("EOF while parsing", &|| "Der Text endet zu früh – fehlt eine schließende Klammer?".into()),
        ("expected", &|| "Hier steht etwas Unerwartetes.".into()),
    ];
    for (needle, make) in rules {
        if m.contains(needle) {
            return make();
        }
    }
    "Der Text ist an dieser Stelle nicht verständlich.".into()
}

fn german_notation(why: &str) -> String {
    let map = [
        ("unclosed `e(`", "„e(“ wird nicht geschlossen."),
        ("empty step pattern", "das Muster ist leer."),
        ("empty note pattern", "das Muster ist leer."),
        ("expected e(hits", "erwartet e(schläge,schritte[,versatz])."),
        ("missing closing", "eine schließende Klammer fehlt."),
        ("unexpected closing bracket", "eine Klammer wird geschlossen, die nie geöffnet wurde."),
        ("must follow a note", "„*N“ muss hinter einer Note stehen."),
        ("expected a repeat count", "nach „*“ fehlt die Anzahl."),
        ("missing note before modifiers", "vor den Zeichen fehlt eine Note."),
        ("bad probability", "die Wahrscheinlichkeit ist keine Zahl."),
        ("needs a velocity", "„@“ braucht eine Lautstärke wie @0.7."),
        ("unknown modifier", "unbekanntes Zeichen."),
    ];
    map.iter().find(|(k, _)| why.contains(k)).map(|(_, v)| (*v).to_owned()).unwrap_or_else(|| "unbekannte Note oder Zeichen.".into())
}

/// Line (1-based) of the first line whose words start with `words`.
fn find_line(src: &str, words: &[&str], from: usize) -> Option<usize> {
    src.lines().enumerate().skip(from).find_map(|(i, l)| {
        let mut it = l.split_whitespace();
        words.iter().all(|w| it.next() == Some(*w)).then_some(i + 1)
    })
}

/// Best-effort position of a validation error in the text form (track / pattern / section lines).
fn locate(src: &str, detail: &str) -> (Option<usize>, Option<usize>) {
    let is_json = src.trim_start().starts_with('{');
    let column_of = |line: usize, needle: &str| -> Option<usize> {
        let l = src.lines().nth(line - 1)?;
        l.find(needle).map(|c| l[..c].chars().count() + 1)
    };
    if let Some(track) = quoted_after(detail, "track ") {
        if is_json {
            let needle = format!("\"{track}\"");
            let line = src.lines().position(|l| l.contains(&needle)).map(|i| i + 1);
            return (line, line.and_then(|l| column_of(l, &needle)));
        }
        let Some(track_line) = find_line(src, &["track", track], 0) else { return (None, None) };
        if let Some(pattern) = quoted_after(detail, "pattern ") {
            if let Some(pl) = find_line(src, &["pattern", pattern], track_line) {
                let col = quoted_after(detail, "notation error at").and_then(|tok| column_of(pl, tok));
                return (Some(pl), col.or(Some(1)));
            }
        }
        if detail.contains("play") {
            if let Some(pl) = find_line(src, &["play"], track_line) {
                return (Some(pl), Some(1));
            }
        }
        return (Some(track_line), Some(1));
    }
    if !is_json {
        if detail.contains("section") && let Some(name) = first_quoted(detail) {
            if let Some(l) = find_line(src, &["section", name], 0) {
                return (Some(l), Some(1));
            }
            if let Some(l) = find_line(src, &["arrange"], 0) {
                return (Some(l), column_of(l, name));
            }
        }
        let song_field = ["bpm", "swing", "key", "version"].into_iter().find(|f| detail.contains(f));
        if let Some(f) = song_field
            && let Some(l) = find_line(src, &["song"], 0)
        {
            return (Some(l), column_of(l, &format!("{f}=")));
        }
    }
    (None, None)
}

/// Turns an engine error into a [`Problem`] for the song text `src`.
pub fn problem(err: &SynthError, src: &str) -> Problem {
    let detail = err.to_string();
    let raw = match err {
        SynthError::Parse(m) | SynthError::Invalid(m) => m.clone(),
        other => other.to_string(),
    };
    // Text parser: "line N: …".
    if let Some((line, rest)) = split_line_prefix(&raw) {
        let column = first_quoted(rest).and_then(|tok| src.lines().nth(line - 1).and_then(|l| l.find(tok).map(|c| l[..c].chars().count() + 1)));
        return Problem { line: Some(line), column: column.or(Some(1)), message: german(rest), detail };
    }
    // JSON: "… at line L column C".
    let (pos, rest) = split_json_position(&raw);
    if let Some((line, column)) = pos {
        return Problem { line: Some(line), column: Some(column), message: german(rest), detail };
    }
    let (line, column) = locate(src, &raw);
    let message = match err {
        SynthError::Cancelled => "Abgebrochen.".into(),
        SynthError::Io(_) => "Dateifehler beim Schreiben der Musik.".into(),
        _ => german(&raw),
    };
    Problem { line, column, message, detail }
}

fn problem_error(p: Problem) -> AppError {
    let message = match (p.line, p.column) {
        (Some(l), Some(c)) => format!("Zeile {l}, Spalte {c}: {}", p.message),
        (Some(l), None) => format!("Zeile {l}: {}", p.message),
        _ => p.message,
    };
    AppError::new("invalid_song", message).with_detail(p.detail)
}

fn synth_error(err: SynthError) -> AppError {
    match err {
        SynthError::Cancelled => AppError::new("canceled", "Abgebrochen."),
        SynthError::UnknownPreset(id) => AppError::invalid(format!("Den Stil „{id}“ gibt es nicht.")),
        SynthError::Io(e) => AppError::from(e),
        other => problem_error(problem(&other, "")),
    }
}

// ---------------------------------------------------------------------------------------------------------
// Pure helpers (also used by tests)
// ---------------------------------------------------------------------------------------------------------

/// What the UI needs to show about a song.
#[derive(Debug, Clone, Serialize)]
pub struct SongView {
    /// The song text (compact text form).
    pub text: String,
    pub title: String,
    pub bpm: f32,
    pub key: String,
    pub scale: fanout_synth::Scale,
    pub seed: u64,
    pub duration_ms: f64,
    pub grid: BeatGrid,
}

pub fn view(song: &Song, text: Option<String>) -> Result<SongView, SynthError> {
    let timeline = song.timeline()?;
    Ok(SongView {
        text: text.unwrap_or_else(|| song.to_text()),
        title: song.title.clone(),
        bpm: song.bpm,
        key: song.key.clone(),
        scale: song.scale,
        seed: song.seed,
        duration_ms: song.duration_secs() * 1000.0,
        grid: beat_grid(song, &timeline),
    })
}

/// Parses and validates a song (text form or JSON) with size and length limits.
pub fn parse_song(src: &str) -> Result<Song, Problem> {
    if src.len() > MAX_TEXT_BYTES {
        return Err(Problem { line: None, column: None, message: "Der Text ist zu lang.".into(), detail: format!("more than {MAX_TEXT_BYTES} bytes") });
    }
    if src.trim().is_empty() {
        return Err(Problem { line: None, column: None, message: "Der Text ist leer.".into(), detail: "empty".into() });
    }
    let song = Song::parse(src).map_err(|e| problem(&e, src))?;
    if song.duration_secs() > MAX_SECONDS {
        return Err(Problem {
            line: None,
            column: None,
            message: format!("Das Stück ist länger als {} Minuten.", (MAX_SECONDS / 60.0) as u32),
            detail: format!("{:.0} s", song.duration_secs()),
        });
    }
    Ok(song)
}

/// Result of checking a song text: either a view of the song or the problems.
#[derive(Debug, Clone, Serialize)]
pub struct SongCheck {
    pub ok: bool,
    pub problems: Vec<Problem>,
    pub song: Option<SongView>,
}

pub fn check(src: &str) -> SongCheck {
    match parse_song(src).and_then(|s| view(&s, Some(src.to_owned())).map_err(|e| problem(&e, src))) {
        Ok(v) => SongCheck { ok: true, problems: vec![], song: Some(v) },
        Err(p) => SongCheck { ok: false, problems: vec![p], song: None },
    }
}

pub fn instantiate(preset: &str, params: &PresetParams) -> Result<SongView, AppError> {
    if let Some(s) = params.seconds
        && !(1.0..=MAX_SECONDS).contains(&s)
    {
        return Err(AppError::invalid(format!("Die Länge muss zwischen 1 Sekunde und {} Minuten liegen.", (MAX_SECONDS / 60.0) as u32)));
    }
    let song = presets::instantiate(preset, params).map_err(synth_error)?;
    view(&song, None).map_err(synth_error)
}

/// Finished music render.
#[derive(Debug, Clone, Serialize)]
pub struct MusicRender {
    /// WAV file in the cache.
    pub path: String,
    pub duration_ms: f64,
    pub grid: BeatGrid,
    pub lufs: Option<f32>,
    pub peak_db: Option<f32>,
    pub hash: String,
    pub cached: bool,
}

/// Writes `bytes` atomically (temp file + rename) so a cancelled or crashed render leaves no half file.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Renders `song` into `dir/<hash>.wav` (or returns the cached file). `progress` gets 0..1 and returns false
/// to cancel.
pub fn render_song_to(dir: &Path, song: &Song, progress: &mut dyn FnMut(f32) -> bool) -> Result<MusicRender, SynthError> {
    let hash = hash_key(&[CACHE_VERSION, song.to_json().as_bytes()]);
    let path = dir.join(format!("music-{hash}.wav"));
    let timeline = song.timeline()?;
    let grid = beat_grid(song, &timeline);
    if path.is_file() {
        return Ok(MusicRender { path: path.to_string_lossy().into_owned(), duration_ms: grid.duration_ms, grid, lufs: None, peak_db: None, hash, cached: true });
    }
    let out = fanout_synth::render_with(song, &RenderOptions::default(), progress)?;
    write_atomic(&path, &out.mix.to_wav(BitDepth::Pcm24))?;
    Ok(MusicRender {
        path: path.to_string_lossy().into_owned(),
        duration_ms: out.mix.duration_ms(),
        grid: out.grid,
        lufs: Some(out.lufs),
        peak_db: Some(out.peak_db),
        hash,
        cached: false,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct SfxRender {
    pub path: String,
    pub duration_ms: f64,
    pub hash: String,
}

pub fn check_sfx(markers: &[SfxMarker], duration_ms: f64) -> AppResult<()> {
    if !(duration_ms.is_finite() && duration_ms > 0.0 && duration_ms <= MAX_SECONDS * 1000.0) {
        return Err(AppError::invalid("Die Länge der Effekte ist ungültig."));
    }
    if markers.len() > MAX_SFX_MARKERS {
        return Err(AppError::invalid("Zu viele Effekte auf einmal."));
    }
    let bad = markers.iter().any(|m| {
        !m.at_ms.is_finite()
            || m.at_ms < 0.0
            || m.at_ms > duration_ms
            || !m.gain_db.is_finite()
            || !(-60.0..=12.0).contains(&m.gain_db)
            || m.length_ms.is_some_and(|l| !l.is_finite() || !(10.0..=30_000.0).contains(&l))
    });
    if bad {
        return Err(AppError::invalid("Ein Effekt liegt außerhalb des Videos oder hat ungültige Werte."));
    }
    Ok(())
}

/// Renders an SFX stem (exactly `duration_ms` long) into `dir`.
pub fn render_sfx_to(dir: &Path, markers: &[SfxMarker], duration_ms: f64, seed: u64) -> Result<SfxRender, SynthError> {
    let key_src = serde_json::to_string(&(markers, duration_ms.round() as u64, seed)).unwrap_or_default();
    let hash = hash_key(&[CACHE_VERSION, b"sfx", key_src.as_bytes()]);
    let path = dir.join(format!("sfx-{hash}.wav"));
    if !path.is_file() {
        let pcm = fanout_synth::render_sfx(markers, Some(duration_ms), seed);
        write_atomic(&path, &pcm.to_wav(BitDepth::Pcm24))?;
    }
    Ok(SfxRender { path: path.to_string_lossy().into_owned(), duration_ms, hash })
}

// ---------------------------------------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------------------------------------

fn synth_dir(app: &AppHandle) -> AppResult<PathBuf> {
    engine::media_cache(app, "synth")
}

fn crashed(e: impl std::fmt::Display) -> AppError {
    AppError::new("internal", "Die Musik-Erzeugung ist abgestürzt.").with_detail(e.to_string())
}

/// All style presets (id, English name/description, tempo, key, tags; the UI has German labels per id).
#[tauri::command]
pub fn synth_presets() -> Vec<PresetInfo> {
    presets::list()
}

/// A song from a preset (`bpm`, `key`, `scale`, `seconds`, `intensity`, `variation`), as text plus beat grid.
#[tauri::command]
pub fn synth_instantiate(preset: String, params: Option<PresetParams>) -> AppResult<SongView> {
    instantiate(&preset, &params.unwrap_or_default())
}

/// Parses and validates a song text (or JSON). Never fails: problems come back with German messages and
/// line/column.
#[tauri::command]
pub fn synth_check(text: String) -> SongCheck {
    check(&text)
}

/// Converts a song (text or JSON) into the other form.
#[tauri::command]
pub fn synth_convert(text: String, to: String) -> AppResult<String> {
    let song = parse_song(&text).map_err(problem_error)?;
    Ok(if to == "json" { song.to_json() } else { song.to_text() })
}

/// Renders a song into the cache as 24-bit WAV. `seconds` fits it to that length first.
#[tauri::command]
pub async fn synth_render(app: AppHandle, state: State<'_, EngineState>, job_id: String, text: String, seconds: Option<f64>) -> AppResult<MusicRender> {
    let mut song = parse_song(&text).map_err(problem_error)?;
    if let Some(s) = seconds {
        if !(1.0..=MAX_SECONDS).contains(&s) {
            return Err(AppError::invalid("Die gewünschte Länge ist ungültig."));
        }
        song = fanout_synth::fit_length(&song, s).map_err(synth_error)?;
    }
    let dir = synth_dir(&app)?;
    let job = state.job(&job_id);
    let cancel = job.handle.media.clone();
    let reporter = Reporter::new(&app, &job_id);
    tokio::task::spawn_blocking(move || {
        render_song_to(&dir, &song, &mut |f| {
            reporter.emit("music", f as f64, None, None);
            !cancel.is_cancelled()
        })
    })
    .await
    .map_err(crashed)?
    .map_err(synth_error)
}

/// The beat grid of a song without rendering it.
#[tauri::command]
pub fn synth_beat_grid(text: String) -> AppResult<BeatGrid> {
    let song = parse_song(&text).map_err(problem_error)?;
    Ok(view(&song, Some(String::new())).map_err(synth_error)?.grid)
}

/// Renders sound effects at timeline times (cuts, text starts) into one stem of `duration_ms`.
#[tauri::command]
pub async fn synth_sfx(app: AppHandle, markers: Vec<SfxMarker>, duration_ms: f64, seed: Option<u64>) -> AppResult<SfxRender> {
    check_sfx(&markers, duration_ms)?;
    let dir = synth_dir(&app)?;
    let seed = seed.unwrap_or(1);
    tokio::task::spawn_blocking(move || render_sfx_to(&dir, &markers, duration_ms, seed)).await.map_err(crashed)?.map_err(synth_error)
}

/// The song format documentation (Markdown), e.g. for an "Anleitung" view or an agent.
#[tauri::command]
pub fn synth_docs() -> &'static str {
    fanout_synth::DOCS
}

/// Image sharpness (variance of the Laplacian) at source times of a video, used to pick the best segments
/// for "Aus Clips erstellen". `null` where no frame could be read.
#[tauri::command]
pub async fn clip_sharpness(app: AppHandle, state: State<'_, EngineState>, path: String, times_ms: Vec<u64>, trust: Option<Trust>) -> AppResult<Vec<Option<f64>>> {
    PathGate::new(&app, &state, trust.unwrap_or_default())?.check(&path)?;
    if times_ms.len() > 64 {
        return Err(AppError::invalid("Zu viele Zeitpunkte auf einmal."));
    }
    let ff = crate::media::ffmpeg(&app, &state).await?;
    let file = PathBuf::from(&path);
    let mut out = Vec::with_capacity(times_ms.len());
    for t in times_ms {
        out.push(fanout_media::analysis::sharpness_at(&ff, &file, t, None).await.ok());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_parse_errors_have_german_message_and_position() {
        let src = "song bpm=120\nsection drop 4\nfoo bar\n";
        let p = parse_song(src).unwrap_err();
        assert_eq!(p.line, Some(3));
        assert_eq!(p.column, Some(1));
        assert!(p.message.contains("Unbekannte Zeile „foo“"), "{}", p.message);

        let src = "song bpm=120\nsection drop x\n";
        let p = parse_song(src).unwrap_err();
        assert_eq!(p.line, Some(2));
        assert_eq!(p.column, Some(14));
        assert!(p.message.contains("„x“"), "{}", p.message);

        let src = "song bpm=120 title=\"open\nsection drop 4\n";
        let p = parse_song(src).unwrap_err();
        assert_eq!(p.line, Some(1));
        assert!(p.message.contains("Anführungszeichen"), "{}", p.message);
    }

    #[test]
    fn validation_errors_are_located_on_the_right_line() {
        let src = "song bpm=120 key=E\nsection drop 4\n\ntrack kick kick\n  pattern main steps=\"x...\"\ntrack bass synth preset=bass\n  pattern a notes=\"1 [3 5\"\n";
        let p = parse_song(src).unwrap_err();
        assert_eq!(p.line, Some(7), "{p:?}");
        assert!(p.message.starts_with("Muster nicht lesbar"), "{}", p.message);
        assert!(p.message.contains("Klammer"), "{}", p.message);

        let src = "song bpm=120\nsection drop 4\ntrack kick kick\n  pattern main steps=\"x...\"\n  play drop=other\n";
        let p = parse_song(src).unwrap_err();
        assert_eq!(p.line, Some(5), "{p:?}");
        assert!(p.message.contains("„other“"), "{}", p.message);

        let src = "song bpm=1000\nsection drop 4\ntrack kick kick\n  pattern main steps=\"x...\"\n";
        let p = parse_song(src).unwrap_err();
        assert_eq!(p.line, Some(1));
        assert_eq!(p.column, Some(6));
        assert!(p.message.contains("Tempo"), "{}", p.message);
    }

    #[test]
    fn json_errors_keep_serde_position() {
        let src = "{\n  \"version\": 1,\n  \"bpm\": 120,\n  \"sections\": [{\"kind\": \"dropp\", \"bars\": 4}],\n  \"tracks\": []\n}";
        let p = parse_song(src).unwrap_err();
        assert_eq!(p.line, Some(4), "{p:?}");
        assert!(p.column.is_some());
        assert!(p.message.contains("„dropp“"), "{}", p.message);

        let p = parse_song("{ \"bpm\": 120,").unwrap_err();
        assert!(p.message.contains("endet zu früh"), "{}", p.message);
        assert!(parse_song("   ").unwrap_err().message.contains("leer"));
    }

    #[test]
    fn check_returns_view_with_grid() {
        let c = check("song bpm=120\nsection intro 2\nsection drop 2\ntrack kick kick\n  pattern main lib=kick.four_on_floor\n");
        assert!(c.ok, "{:?}", c.problems);
        let v = c.song.unwrap();
        assert_eq!(v.grid.bars_ms.len(), 4);
        assert_eq!(v.grid.beats_ms.len(), 16);
        assert!((v.duration_ms - 8000.0).abs() < 1.0);
        assert!(v.text.starts_with("song bpm=120"));
        let bad = check("song bpm=120");
        assert!(!bad.ok && bad.song.is_none() && bad.problems.len() == 1);
    }

    #[test]
    fn presets_instantiate_with_params_and_reject_bad_length() {
        assert!(synth_presets().len() >= 10);
        let params = PresetParams { seconds: Some(12.0), intensity: Some(0.3), variation: Some(2), ..Default::default() };
        let v = instantiate("lofi_chill", &params).unwrap();
        assert!((v.duration_ms - 12_000.0).abs() < 50.0, "{}", v.duration_ms);
        assert!(check(&v.text).ok, "preset text must parse again");
        assert!(instantiate("nope", &PresetParams::default()).unwrap_err().message.contains("„nope“"));
        assert!(instantiate("house", &PresetParams { seconds: Some(0.2), ..Default::default() }).is_err());
    }

    #[test]
    fn renders_a_preset_to_wav_and_caches_it() {
        let dir = tempfile::tempdir().unwrap();
        let v = instantiate("techno_driving", &PresetParams { seconds: Some(4.0), ..Default::default() }).unwrap();
        let song = parse_song(&v.text).unwrap();
        let mut calls = 0;
        let r = render_song_to(dir.path(), &song, &mut |_| {
            calls += 1;
            true
        })
        .unwrap();
        assert!(!r.cached && calls > 0);
        let bytes = std::fs::read(&r.path).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert!(bytes.len() > 48_000 * 3 * 2 * 3, "about 4 s of 24-bit stereo");
        assert!((r.duration_ms - 4000.0).abs() < 50.0);
        assert!(!r.grid.beats_ms.is_empty());
        let again = render_song_to(dir.path(), &song, &mut |_| true).unwrap();
        assert!(again.cached && again.path == r.path);
    }

    #[test]
    fn render_can_be_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let v = instantiate("house", &PresetParams { seconds: Some(6.0), ..Default::default() }).unwrap();
        let song = parse_song(&v.text).unwrap();
        let err = render_song_to(dir.path(), &song, &mut |_| false).unwrap_err();
        assert!(matches!(err, SynthError::Cancelled));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "no partial file");
        assert_eq!(synth_error(err).code, "canceled");
    }

    #[test]
    fn sfx_stem_renders_and_validates() {
        use fanout_synth::SfxKind;
        let dir = tempfile::tempdir().unwrap();
        let markers = vec![
            SfxMarker { at_ms: 1000.0, kind: SfxKind::Whoosh, length_ms: None, gain_db: -3.0 },
            SfxMarker { at_ms: 2000.0, kind: SfxKind::Impact, length_ms: Some(800.0), gain_db: 0.0 },
        ];
        check_sfx(&markers, 3000.0).unwrap();
        let r = render_sfx_to(dir.path(), &markers, 3000.0, 1).unwrap();
        assert!(std::fs::metadata(&r.path).unwrap().len() > 1000);
        let late = vec![SfxMarker { at_ms: 5000.0, kind: SfxKind::Riser, length_ms: None, gain_db: 0.0 }];
        assert!(check_sfx(&late, 3000.0).is_err());
        assert!(check_sfx(&markers, f64::NAN).is_err());
    }
}
