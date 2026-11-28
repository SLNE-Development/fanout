//! Renders every preset (plus an SFX stem and a text-DSL song) to `target/synth-demo/*.wav`.
//!
//! `cargo run --release -p fanout-synth --example demo [seconds]`

use std::path::PathBuf;
use std::time::Instant;

use fanout_synth::{BitDepth, PresetParams, SfxKind, SfxMarker, Song, presets, render, render_sfx};

fn main() {
    let seconds: Option<f64> = std::env::args().nth(1).and_then(|s| s.parse().ok());
    let dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"))
        .join("synth-demo");
    std::fs::create_dir_all(&dir).expect("create output dir");
    for p in presets::list() {
        let song = presets::instantiate(
            p.id,
            &PresetParams {
                seconds,
                ..Default::default()
            },
        )
        .expect("preset");
        let t = Instant::now();
        let out = render(&song).expect("render");
        let path = dir.join(format!("{}.wav", p.id));
        out.mix.write_wav(&path, BitDepth::Pcm16).expect("write");
        println!(
            "{:<18} {:>6.1}s audio in {:>5.2}s  {:>6.1} LUFS  peak {:>5.1} dBFS  {:>3} bars  -> {}",
            p.id,
            out.mix.duration_ms() / 1000.0,
            t.elapsed().as_secs_f64(),
            out.lufs,
            out.peak_db,
            out.grid.bars_ms.len(),
            path.display()
        );
    }
    let markers: Vec<SfxMarker> = SfxKind::ALL
        .iter()
        .enumerate()
        .map(|(i, &kind)| SfxMarker {
            at_ms: 4500.0 + i as f64 * 5000.0,
            kind,
            length_ms: None,
            gain_db: 0.0,
        })
        .collect();
    let sfx = render_sfx(&markers, None, 1);
    let path = dir.join("sfx.wav");
    sfx.write_wav(&path, BitDepth::Pcm16).expect("write sfx");
    println!(
        "sfx stem: {:.1}s -> {}",
        sfx.duration_ms() / 1000.0,
        path.display()
    );

    let song = Song::from_text(include_str!("../tests/data/acid.song")).expect("parse text song");
    let out = render(&song).expect("render text song");
    let path = dir.join("text_acid.wav");
    out.mix.write_wav(&path, BitDepth::Pcm16).expect("write");
    println!(
        "text song: {:.1}s, {:.1} LUFS -> {}",
        out.mix.duration_ms() / 1000.0,
        out.lufs,
        path.display()
    );
}
