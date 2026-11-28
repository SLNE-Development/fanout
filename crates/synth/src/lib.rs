//! # fanout-synth
//!
//! A deterministic, offline music engine: write background music as code (JSON or a compact text
//! DSL), render it to 48 kHz stereo WAV. Everything is synthesised – no samples, no network.
//!
//! ```no_run
//! use fanout_synth::{presets, render, BitDepth, PresetParams};
//!
//! let song = presets::instantiate("techno_driving", &PresetParams {
//!     seconds: Some(60.0),
//!     ..Default::default()
//! }).unwrap();
//! let out = render::render(&song).unwrap();
//! out.mix.write_wav("music.wav", BitDepth::Pcm24).unwrap();
//! println!("beats at {:?}", &out.grid.beats_ms[..8]);
//! ```
//!
//! See `README.md` for the song format and the pattern mini-notation.

pub mod dsp;
pub mod error;
pub mod fit;
pub mod instrument;
pub mod notation;
pub mod presets;
pub mod render;
pub mod rng;
pub mod sequence;
pub mod sfx;
pub mod song;
pub mod text;
pub mod theory;

pub use dsp::SAMPLE_RATE;
pub use error::{Error, Result};
pub use fit::fit_length;
pub use instrument::{Instrument, SynthPatch, SynthPreset};
pub use presets::{PresetInfo, PresetParams};
pub use render::{BitDepth, Pcm, RenderOptions, Rendered, Stem, render, render_with};
pub use sequence::{BeatGrid, SectionMark};
pub use sfx::{SfxKind, SfxMarker, render_sfx};
pub use song::{Pattern, Section, SectionKind, Song, Track};
pub use theory::Scale;

/// The README (format and DSL specification), suitable as tool documentation for an LLM.
pub const DOCS: &str = include_str!("../README.md");

/// JSON schema of [`Song`] (for MCP tool input schemas).
#[cfg(feature = "schema")]
pub fn song_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Song)).expect("schema serializes")
}

#[cfg(all(test, feature = "schema"))]
mod schema_tests {
    #[test]
    fn schema_has_tracks() {
        let s = super::song_schema().to_string();
        assert!(s.contains("tracks") && s.contains("bpm"));
    }
}
