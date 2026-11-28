use fanout_synth::dsp::db_to_gain;
use fanout_synth::render::{BitDepth, RenderOptions, render_with};
use fanout_synth::song::SectionKind;
use fanout_synth::{
    Error, PresetParams, SfxKind, SfxMarker, Song, fit_length, presets, render, render_sfx,
};

fn preset(id: &str, seconds: f64, variation: u64) -> Song {
    presets::instantiate(
        id,
        &PresetParams {
            seconds: Some(seconds),
            variation: Some(variation),
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn same_seed_renders_identical_bytes() {
    let a = render(&preset("techno_driving", 12.0, 3)).unwrap();
    let b = render(&preset("techno_driving", 12.0, 3)).unwrap();
    assert_eq!(a.mix.to_wav(BitDepth::Pcm16), b.mix.to_wav(BitDepth::Pcm16));
    assert_eq!(a.mix.to_wav(BitDepth::Pcm24), b.mix.to_wav(BitDepth::Pcm24));
    let c = render(&preset("techno_driving", 12.0, 4)).unwrap();
    assert_ne!(
        a.mix.samples, c.mix.samples,
        "a different variation sounds different"
    );
}

#[test]
fn seed_changes_probabilistic_hits_only_via_seed() {
    let mut s = Song::from_text(include_str!("data/acid.song")).unwrap();
    let a = render(&s).unwrap();
    s.seed = 99;
    let b = render(&s).unwrap();
    assert_ne!(a.mix.samples, b.mix.samples);
    s.seed = 3;
    let c = render(&s).unwrap();
    assert_eq!(a.mix.samples, c.mix.samples);
}

#[test]
fn every_preset_is_clean_and_within_ceiling() {
    let ceiling = db_to_gain(-1.0);
    for p in presets::list() {
        for (variation, intensity) in [(0, 0.6), (2, 0.0), (5, 1.0)] {
            let song = presets::instantiate(
                p.id,
                &PresetParams {
                    seconds: Some(10.0),
                    variation: Some(variation),
                    intensity: Some(intensity),
                    ..Default::default()
                },
            )
            .unwrap();
            let out = render(&song).unwrap();
            assert!(
                out.mix.samples.iter().all(|x| x.is_finite()),
                "{} has NaN/inf",
                p.id
            );
            let peak = out.mix.samples.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(peak <= ceiling + 1e-6, "{} peak {peak}", p.id);
            assert!(peak > 0.1, "{} is (nearly) silent", p.id);
            assert!(
                out.lufs > -24.0 && out.lufs < -10.0,
                "{} loudness {}",
                p.id,
                out.lufs
            );
        }
    }
}

#[test]
fn text_and_json_round_trip_for_all_presets() {
    for p in presets::list() {
        let song = presets::instantiate(
            p.id,
            &PresetParams {
                variation: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        let text = song.to_text();
        let back = Song::from_text(&text).unwrap_or_else(|e| panic!("{}: {e}\n{text}", p.id));
        assert_eq!(song, back, "{} text round trip", p.id);
        assert_eq!(back.to_text(), text);
        let json = song.to_json();
        assert_eq!(
            Song::from_json(&json).unwrap(),
            song,
            "{} json round trip",
            p.id
        );
        assert_eq!(Song::parse(&json).unwrap(), song);
    }
    let s = Song::from_text(include_str!("data/acid.song")).unwrap();
    assert_eq!(Song::from_text(&s.to_text()).unwrap(), s);
}

#[test]
fn length_fitting_is_exact_and_ends_with_outro() {
    for id in [
        "techno_driving",
        "lofi_chill",
        "ambient_cinematic",
        "pop_corporate",
        "dnb",
    ] {
        for secs in [6.0, 15.0, 30.0, 47.3, 60.0, 95.0, 240.0] {
            let song = preset(id, secs, 0);
            assert!(
                (song.duration_secs() - secs).abs() < 1e-3,
                "{id} {secs}: {}",
                song.duration_secs()
            );
            let tl = song.timeline().unwrap();
            assert_eq!(tl.last().unwrap().kind, SectionKind::Outro, "{id} {secs}");
            if secs <= 60.0 {
                let out = render(&song).unwrap();
                let expected = (secs * 48_000.0).round() as usize;
                assert!(
                    out.mix.frames().abs_diff(expected) <= 1,
                    "{id} {secs}: {} frames",
                    out.mix.frames()
                );
                assert!((out.grid.duration_ms - secs * 1000.0).abs() < 1.0);
            }
        }
    }
    // Fitting an already fitted song keeps the length.
    let s = preset("house", 33.0, 0);
    let again = fit_length(&s, 33.0).unwrap();
    assert!((again.duration_secs() - 33.0).abs() < 1e-3);
}

#[test]
fn beat_grid_matches_tempo_and_sections() {
    let mut s = Song::from_text(include_str!("data/acid.song")).unwrap();
    s.bpm = 120.0;
    let out = render(&s).unwrap();
    let g = &out.grid;
    assert_eq!(g.beat_ms, 500.0);
    assert_eq!(g.bar_ms, 2000.0);
    assert_eq!(g.bars_ms.len(), 16);
    assert_eq!(g.beats_ms.len(), 64);
    assert_eq!(g.beats_ms[5], 2500.0);
    assert_eq!(g.bars_ms[3], 6000.0);
    assert_eq!(g.duration_ms, 32_000.0);
    let names: Vec<&str> = g.sections.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["intro", "drop", "outro"]);
    assert_eq!(g.sections[1].start_ms, 8000.0);
    assert_eq!(g.sections[1].end_ms, 24_000.0);
    for w in g.sections.windows(2) {
        assert_eq!(w[0].end_ms, w[1].start_ms);
    }
    assert_eq!(out.mix.frames(), 32 * 48_000);
}

#[test]
fn kick_lands_on_the_grid() {
    let s = Song::from_text(
        "song bpm=120\nsection main 2\ntrack kick kick\n  pattern main steps=\"x...............\"\nmaster glue=0",
    )
    .unwrap();
    let out = render_with(
        &s,
        &RenderOptions {
            master: false,
            ..Default::default()
        },
        &mut |_| true,
    )
    .unwrap();
    let x = &out.mix.samples;
    // Silent before each bar's downbeat, loud right after.
    let bar = 96_000;
    for b in [0usize, 1] {
        let start = b * bar;
        let pre: f32 = if start == 0 {
            0.0
        } else {
            x[(start - 100) * 2].abs()
        };
        let post = x[start * 2..(start + 480) * 2]
            .iter()
            .fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(pre < 0.01, "pre {pre}");
        assert!(post > 0.3, "post {post}");
    }
}

#[test]
fn notes_start_and_stop_without_clicks() {
    let s = Song::from_text(
        "song bpm=120 key=A\nsection main 2\n\
         track tone synth preset=basic osc=sine cutoff=1 resonance=0 attack=0 release=0 decay=0.1 sustain=1\n\
         \x20 pattern main notes=\"1 . 5 . 1' _ . 3 1 1 1 1 . . . .\"",
    )
    .unwrap();
    let out = render_with(
        &s,
        &RenderOptions {
            master: false,
            ..Default::default()
        },
        &mut |_| true,
    )
    .unwrap();
    let x = &out.mix.samples;
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.05);
    let max_step = x
        .as_chunks::<2>()
        .0
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs())
        .fold(0.0f32, f32::max);
    // A 880 Hz sine moves at most 2π·880/48000 ≈ 0.115 of its amplitude per sample.
    assert!(max_step / peak < 0.15, "step {max_step} vs peak {peak}");
}

#[test]
fn sfx_are_aligned_to_markers() {
    let markers = [
        SfxMarker {
            at_ms: 3000.0,
            kind: SfxKind::Riser,
            length_ms: Some(2000.0),
            gain_db: 0.0,
        },
        SfxMarker {
            at_ms: 6000.0,
            kind: SfxKind::Impact,
            length_ms: Some(1500.0),
            gain_db: 0.0,
        },
    ];
    let pcm = render_sfx(&markers, Some(9000.0), 7);
    assert_eq!(pcm.frames(), 9 * 48_000);
    let energy = |from_ms: f64, to_ms: f64| -> f32 {
        let a = (from_ms * 48.0) as usize * 2;
        let b = (to_ms * 48.0) as usize * 2;
        pcm.samples[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a) as f32
    };
    assert!(
        energy(500.0, 900.0) < 1e-8,
        "silent before the riser starts"
    );
    assert!(
        energy(2500.0, 2990.0) > 10.0 * energy(1000.0, 1500.0),
        "riser grows toward the cut"
    );
    assert!(
        energy(5000.0, 5990.0) < energy(6000.0, 6300.0) * 0.01,
        "impact starts at its marker"
    );
    assert!(
        pcm.samples
            .iter()
            .all(|v| v.is_finite() && v.abs() <= db_to_gain(-1.0) + 1e-6)
    );
    assert_eq!(pcm, render_sfx(&markers, Some(9000.0), 7));
    for kind in SfxKind::ALL {
        let p = render_sfx(
            &[SfxMarker {
                at_ms: 2500.0,
                kind,
                length_ms: None,
                gain_db: 0.0,
            }],
            None,
            1,
        );
        assert!(p.peak_db() > -30.0, "{kind:?} is audible");
    }
}

#[test]
fn stems_progress_and_cancel() {
    let s = preset("house", 8.0, 0);
    let mut last = 0.0;
    let out = render_with(
        &s,
        &RenderOptions {
            stems: true,
            ..Default::default()
        },
        &mut |p| {
            assert!(p >= last);
            last = p;
            true
        },
    )
    .unwrap();
    assert_eq!(last, 1.0);
    assert_eq!(out.stems.len(), s.tracks.len() + 1);
    assert!(
        out.stems
            .iter()
            .all(|st| st.pcm.frames() == out.mix.frames())
    );
    let r = render_with(&s, &RenderOptions::default(), &mut |_| false);
    assert!(matches!(r, Err(Error::Cancelled)));
}

#[test]
fn tail_option_extends_and_fades() {
    let s = preset("ambient_cinematic", 10.0, 0);
    let out = render_with(
        &s,
        &RenderOptions {
            tail_ms: 2000.0,
            ..Default::default()
        },
        &mut |_| true,
    )
    .unwrap();
    assert_eq!(out.mix.frames(), 12 * 48_000);
    let last = &out.mix.samples[out.mix.samples.len() - 2..];
    assert!(last.iter().all(|v| v.abs() < 1e-3));
}

#[test]
fn helpful_validation_errors() {
    let bad_note = "song bpm=120\nsection main 1\ntrack b synth\n  pattern main notes=\"c3 h2\"";
    let e = Song::from_text(bad_note).unwrap_err().to_string();
    assert!(e.contains("h2") && e.contains("pattern `main`"), "{e}");

    let bad_ref =
        "song bpm=120\nsection main 1\ntrack b kick\n  pattern main steps=x...\n  play main=fill";
    let e = Song::from_text(bad_ref).unwrap_err().to_string();
    assert!(e.contains("unknown pattern `fill`"), "{e}");

    let bad_field = r#"{"bpm":120,"sections":[{"kind":"main","bars":1}],"tracks":[{"name":"k","instrument":{"type":"kick","tuen":50},"patterns":{"main":{"steps":"x"}}}]}"#;
    let e = Song::from_json(bad_field).unwrap_err().to_string();
    assert!(e.contains("tuen"), "{e}");

    assert!(matches!(
        presets::instantiate("polka", &PresetParams::default()),
        Err(Error::UnknownPreset(_))
    ));
}

/// The examples in the README (shipped to Claude as tool docs) must stay valid.
#[test]
fn readme_examples_parse() {
    let docs = fanout_synth::DOCS;
    let block = |lang: &str| -> String {
        let start = docs.find(&format!("```{lang}\n")).expect("block") + lang.len() + 4;
        let end = docs[start..].find("```").expect("end") + start;
        docs[start..end].to_string()
    };
    let text = Song::parse(&block("text")).unwrap();
    let json = Song::parse(&block("json")).unwrap();
    assert_eq!(text.bpm, json.bpm);
    render(&fit_length(&text, 4.0).unwrap()).unwrap();
    for line in docs
        .lines()
        .filter(|l| l.contains("notes=\"") && l.contains("grid=") && !l.contains('…'))
    {
        let notes = line.split('"').nth(1).unwrap();
        let grid = line
            .split("grid=")
            .nth(1)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap();
        let src = format!(
            "song bpm=120\nsection main 1\ntrack t synth\n  pattern main notes=\"{notes}\" grid={grid}"
        );
        Song::from_text(&src).unwrap_or_else(|e| panic!("{line}: {e}"));
    }
}

#[test]
fn library_patterns_resolve() {
    for (name, _) in presets::library::list() {
        let text =
            format!("song bpm=120\nsection main 1\ntrack t synth\n  pattern main lib={name}");
        Song::from_text(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}
