//! Genre presets. Each preset builds a complete, normal [`Song`] that can be edited further.

pub mod library;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::instrument::*;
use crate::rng::{Rng, hash, hash_str};
use crate::sfx::SfxKind;
use crate::song::*;
use crate::theory::Scale;

/// Parameters for [`instantiate`]. Everything is optional.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct PresetParams {
    pub bpm: Option<f32>,
    /// Key root, e.g. `A`, `F#`.
    pub key: Option<String>,
    pub scale: Option<Scale>,
    /// Fit the song to exactly this many seconds (ends on a bar with the outro).
    pub seconds: Option<f64>,
    /// 0 = sparse and soft, 1 = full and pumping. Default 0.6.
    pub intensity: Option<f32>,
    /// Variation number: different patterns/chords/sounds from the same preset. Default 0.
    pub variation: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PresetInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub bpm: f32,
    pub key: &'static str,
    pub scale: Scale,
    pub tags: Vec<&'static str>,
}

struct Def {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    bpm: f32,
    key: &'static str,
    scale: Scale,
    tags: &'static [&'static str],
    build: fn(&mut Ctx) -> Song,
}

static PRESETS: &[Def] = &[
    Def {
        id: "techno_driving",
        name: "Techno – driving",
        description: "Peak-time techno: pounding kick, rolling bass, acid line, pumping sidechain",
        bpm: 132.0,
        key: "A",
        scale: Scale::Minor,
        tags: &["techno", "energetic", "dance", "driving"],
        build: techno_driving,
    },
    Def {
        id: "techno_dark",
        name: "Techno – dark",
        description: "Dark warehouse techno: rumbling sub, metallic percussion, phrygian stabs",
        bpm: 128.0,
        key: "F",
        scale: Scale::Phrygian,
        tags: &["techno", "dark", "hypnotic"],
        build: techno_dark,
    },
    Def {
        id: "techno_minimal",
        name: "Techno – minimal",
        description: "Minimal techno: tight kick, clicky rims, sparse bass and delayed blips",
        bpm: 124.0,
        key: "D",
        scale: Scale::Minor,
        tags: &["techno", "minimal", "groovy", "subtle"],
        build: techno_minimal,
    },
    Def {
        id: "house",
        name: "House",
        description: "Deep / classic house: four-on-the-floor, offbeat hats, minor-seventh chord stabs",
        bpm: 124.0,
        key: "C",
        scale: Scale::Minor,
        tags: &["house", "dance", "warm", "groovy"],
        build: house,
    },
    Def {
        id: "lofi_chill",
        name: "Lo-fi chill",
        description: "Lo-fi hip-hop for tutorials: swung drums, jazzy keys, vinyl crackle, soft bass",
        bpm: 80.0,
        key: "F",
        scale: Scale::Major,
        tags: &["lofi", "chill", "tutorial", "calm", "background"],
        build: lofi_chill,
    },
    Def {
        id: "ambient_cinematic",
        name: "Ambient / cinematic",
        description: "Slow evolving pads, bells and deep impacts; trailers, intros, b-roll",
        bpm: 70.0,
        key: "D",
        scale: Scale::Minor,
        tags: &["ambient", "cinematic", "calm", "epic", "background"],
        build: ambient_cinematic,
    },
    Def {
        id: "dnb",
        name: "Drum & bass",
        description: "Rolling drum & bass: two-step breaks, reese bass, airy pads",
        bpm: 174.0,
        key: "E",
        scale: Scale::Minor,
        tags: &["dnb", "fast", "energetic", "liquid"],
        build: dnb,
    },
    Def {
        id: "trap",
        name: "Trap / hip-hop",
        description: "Half-time trap: 808 slides, hat rolls, dark bells",
        bpm: 140.0,
        key: "C",
        scale: Scale::HarmonicMinor,
        tags: &["trap", "hiphop", "dark", "urban"],
        build: trap,
    },
    Def {
        id: "pop_corporate",
        name: "Upbeat pop / corporate",
        description: "Bright, positive pop: plucks, piano, claps, I-V-vi-IV; product videos",
        bpm: 112.0,
        key: "G",
        scale: Scale::Major,
        tags: &["pop", "corporate", "upbeat", "happy", "positive"],
        build: pop_corporate,
    },
    Def {
        id: "synthwave",
        name: "Synthwave",
        description: "80s synthwave: gated snare, octave bass, arps, lush supersaw pads",
        bpm: 100.0,
        key: "A",
        scale: Scale::Minor,
        tags: &["synthwave", "retro", "80s", "nostalgic"],
        build: synthwave,
    },
];

/// All presets.
pub fn list() -> Vec<PresetInfo> {
    PRESETS
        .iter()
        .map(|d| PresetInfo {
            id: d.id,
            name: d.name,
            description: d.description,
            bpm: d.bpm,
            key: d.key,
            scale: d.scale,
            tags: d.tags.to_vec(),
        })
        .collect()
}

/// Build a song from a preset.
pub fn instantiate(id: &str, params: &PresetParams) -> Result<Song> {
    let def = PRESETS
        .iter()
        .find(|d| d.id == id)
        .ok_or_else(|| Error::UnknownPreset(id.to_string()))?;
    let variation = params.variation.unwrap_or(0);
    let intensity = params.intensity.unwrap_or(0.6).clamp(0.0, 1.0);
    let mut ctx = Ctx {
        rng: Rng::derive(variation, &[hash_str(id)]),
        variation,
        intensity,
        optional: Vec::new(),
    };
    let mut song = (def.build)(&mut ctx);
    song.bpm = params.bpm.unwrap_or(def.bpm);
    song.key = params.key.clone().unwrap_or_else(|| def.key.to_string());
    song.scale = params.scale.unwrap_or(def.scale);
    song.seed = hash(variation, &[hash_str(id), 1]);
    if variation > 0 {
        song.title = format!("{} (variation {variation})", def.name);
    } else {
        song.title = def.name.to_string();
    }
    // Intensity: drop optional layers, scale glue and pump.
    let optional = std::mem::take(&mut ctx.optional);
    song.tracks.retain(|t| {
        optional
            .iter()
            .find(|(n, _)| n == &t.name)
            .is_none_or(|(_, min)| intensity >= *min)
    });
    song.master.glue = 0.25 + 0.4 * intensity;
    for t in song.tracks.iter_mut() {
        if t.sidechain > 0.0 {
            t.sidechain = (t.sidechain * (0.6 + 0.7 * intensity)).min(1.0);
        }
        if let Instrument::Kick(k) = &mut t.instrument {
            k.drive = (k.drive + (intensity - 0.5) * 0.3).clamp(0.0, 1.0);
        }
    }
    song.validate()?;
    match params.seconds {
        Some(s) => crate::fit::fit_length(&song, s),
        None => Ok(song),
    }
}

struct Ctx {
    rng: Rng,
    variation: u64,
    intensity: f32,
    /// (track name, minimum intensity)
    optional: Vec<(String, f32)>,
}

impl Ctx {
    /// Pick one of the options (option 0 for variation 0).
    fn pick<'a, T: ?Sized>(&mut self, opts: &[&'a T]) -> &'a T {
        if self.variation == 0 {
            opts[0]
        } else {
            opts[self.rng.below(opts.len())]
        }
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        if self.variation == 0 {
            (lo + hi) * 0.5
        } else {
            lo + (hi - lo) * self.rng.next_f32()
        }
    }

    fn optional(&mut self, track: &str, min_intensity: f32) {
        self.optional.push((track.to_string(), min_intensity));
    }
}

// ---------------------------------------------------------------------------------------------
// Builders
// ---------------------------------------------------------------------------------------------

fn lib(name: &str) -> Pattern {
    library::pattern(name).unwrap_or_else(|| panic!("library pattern {name}"))
}

fn steps(s: &str) -> Pattern {
    Pattern {
        steps: Some(s.into()),
        ..Default::default()
    }
}

fn notes(s: &str, grid: u32) -> Pattern {
    Pattern {
        notes: Some(s.into()),
        grid: if grid == 16 { None } else { Some(grid) },
        ..Default::default()
    }
}

trait PatternExt {
    fn gate(self, g: f32) -> Self;
    fn vel(self, v: f32) -> Self;
    fn humanize(self, h: f32) -> Self;
    fn octave(self, o: i32) -> Self;
    fn prob(self, p: f32) -> Self;
}

impl PatternExt for Pattern {
    fn gate(mut self, g: f32) -> Self {
        self.gate = Some(g);
        self
    }
    fn vel(mut self, v: f32) -> Self {
        self.vel = Some(v);
        self
    }
    fn humanize(mut self, h: f32) -> Self {
        self.humanize = Some(h);
        self
    }
    fn octave(mut self, o: i32) -> Self {
        self.octave = Some(o);
        self
    }
    fn prob(mut self, p: f32) -> Self {
        self.prob = Some(p);
        self
    }
}

/// A one-shot trigger every `bars` bars (e.g. a crash at the start of a section).
fn once(bars: u32) -> Pattern {
    let mut s = String::from("x");
    for _ in 1..bars {
        s.push('.');
    }
    Pattern {
        steps: Some(s),
        grid: Some(1),
        ..Default::default()
    }
}

/// A sustained trigger lasting `len` bars, starting after `offset` bars, in a `total`-bar loop.
fn swell(offset: u32, len: u32, total: u32) -> Pattern {
    let mut s = String::new();
    for i in 0..total {
        s.push(if i == offset {
            'x'
        } else if i > offset && i < offset + len {
            '_'
        } else {
            '.'
        });
    }
    Pattern {
        steps: Some(s),
        grid: Some(1),
        ..Default::default()
    }
}

/// Raise a degree token by an octave (`6,` → `6`, `1` → `1'`).
fn octave_up(d: &str) -> String {
    match d.strip_suffix(',') {
        Some(x) => x.to_string(),
        None => format!("{d}'"),
    }
}

fn track(name: &str, instrument: Instrument) -> Track {
    Track {
        name: name.into(),
        instrument,
        gain: 0.0,
        pan: 0.0,
        mute: false,
        reverb: 0.0,
        delay: 0.0,
        sidechain: 0.0,
        fx: Vec::new(),
        patterns: BTreeMap::new(),
        play: BTreeMap::new(),
        automation: Vec::new(),
    }
}

trait TrackExt {
    fn pat(self, name: &str, p: Pattern) -> Self;
    fn play(self, key: &str, names: &str) -> Self;
    fn gain(self, db: f32) -> Self;
    fn pan(self, p: f32) -> Self;
    fn sends(self, reverb: f32, delay: f32) -> Self;
    fn sidechain(self, x: f32) -> Self;
    fn fx(self, e: Effect) -> Self;
    fn auto(self, a: Automation) -> Self;
}

impl TrackExt for Track {
    fn pat(mut self, name: &str, p: Pattern) -> Self {
        self.patterns.insert(name.into(), p);
        self
    }
    fn play(mut self, key: &str, names: &str) -> Self {
        let v: Vec<String> = names.split(',').map(|s| s.trim().to_string()).collect();
        self.play.insert(
            key.into(),
            if v.len() == 1 {
                PlayRef::One(v.into_iter().next().expect("one"))
            } else {
                PlayRef::Seq(v)
            },
        );
        self
    }
    fn gain(mut self, db: f32) -> Self {
        self.gain = db;
        self
    }
    fn pan(mut self, p: f32) -> Self {
        self.pan = p;
        self
    }
    fn sends(mut self, reverb: f32, delay: f32) -> Self {
        self.reverb = reverb;
        self.delay = delay;
        self
    }
    fn sidechain(mut self, x: f32) -> Self {
        self.sidechain = x;
        self
    }
    fn fx(mut self, e: Effect) -> Self {
        self.fx.push(e);
        self
    }
    fn auto(mut self, a: Automation) -> Self {
        self.automation.push(a);
        self
    }
}

/// Section-relative breakpoint automation (positions 0..1 of the section).
fn ramp(param: Param, section: &str, from: f32, to: f32, curve: Curve) -> Automation {
    Automation {
        param,
        section: Some(section.into()),
        points: vec![(0.0, from), (1.0, to)],
        curve,
        lfo: None,
        relative: true,
    }
}

fn lfo(param: Param, section: Option<&str>, period: f32, min: f32, max: f32) -> Automation {
    Automation {
        param,
        section: section.map(str::to_string),
        points: Vec::new(),
        curve: Curve::Linear,
        lfo: Some(Lfo {
            period,
            min,
            max,
            shape: LfoShape::Sine,
        }),
        relative: false,
    }
}

fn synth(preset: SynthPreset) -> SynthPatch {
    SynthPatch::preset(preset)
}

fn sfx(kind: SfxKind) -> Instrument {
    Instrument::Sfx(SfxParams { kind })
}

fn sections(list: &[(&str, SectionKind, u32)]) -> Vec<Section> {
    list.iter()
        .map(|(n, k, b)| Section {
            name: if *n == k.as_str() {
                String::new()
            } else {
                (*n).to_string()
            },
            kind: *k,
            bars: *b,
        })
        .collect()
}

fn song(secs: Vec<Section>, arrangement: &[&str], swing: f32, tracks: Vec<Track>) -> Song {
    Song {
        version: FORMAT_VERSION,
        title: String::new(),
        bpm: 120.0,
        swing,
        key: "A".into(),
        scale: Scale::Minor,
        seed: 0,
        sections: secs,
        arrangement: arrangement.iter().map(|s| s.to_string()).collect(),
        tracks,
        master: Master::default(),
    }
}

/// Riser over the last 4 bars of each build and an impact + crash on each drop.
fn transitions(build_bars: u32) -> Vec<Track> {
    vec![
        track("riser", sfx(SfxKind::Riser))
            .pat("main", swell(build_bars.saturating_sub(4), 4, build_bars))
            .play("build", "main")
            .gain(-14.0)
            .sends(0.3, 0.0),
        track("impact", sfx(SfxKind::Impact))
            .pat("main", swell(0, 2, 64))
            .play("drop", "main")
            .play("chorus", "main")
            .gain(-8.0)
            .sends(0.25, 0.0),
    ]
}

fn kick(tune: f32, decay: f32, drive: f32) -> Instrument {
    Instrument::Kick(KickParams {
        tune,
        decay,
        drive,
        ..Default::default()
    })
}

fn hat(open: bool, tone: f32) -> Instrument {
    Instrument::Hat(HatParams {
        open,
        tone,
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------------------------
// Presets
// ---------------------------------------------------------------------------------------------

const EDM_ARR: &[&str] = &["intro", "build", "drop", "break", "build", "drop", "outro"];

fn edm_sections(intro: u32, build: u32, drop: u32, brk: u32, outro: u32) -> Vec<Section> {
    sections(&[
        ("intro", SectionKind::Intro, intro),
        ("build", SectionKind::Build, build),
        ("drop", SectionKind::Drop, drop),
        ("break", SectionKind::Break, brk),
        ("outro", SectionKind::Outro, outro),
    ])
}

fn techno_driving(c: &mut Ctx) -> Song {
    let acid = c
        .pick(&["bass.acid_1", "bass.acid_2", "bass.acid_3"])
        .to_string();
    let chords = c.pick(&["1:tri", "1:sus2", "1:min7"]).to_string();
    let tune = c.range(47.0, 53.0);
    let i = c.intensity;
    let mut tracks = vec![
        track("kick", kick(tune, 0.5, 0.3))
            .pat("main", lib("kick.four_on_floor"))
            .play("*", "main")
            .play("break", "-")
            .gain(-3.0),
        track(
            "bass",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.33),
                ..synth(SynthPreset::Bass)
            }),
        )
        .pat("main", lib("bass.rolling").gate(0.45))
        .play("build", "main")
        .play("drop", "main")
        .play("outro", "main")
        .sidechain(0.8)
        .gain(-2.0)
        .auto(ramp(Param::Cutoff, "build", 0.22, 0.36, Curve::Exp)),
        track("clap", Instrument::Clap(ClapParams::default()))
            .pat("main", lib("snare.backbeat"))
            .play("build", "main")
            .play("drop", "main")
            .gain(-4.0)
            .sends(0.25, 0.0),
        track("hat", hat(false, 0.65))
            .pat("main", lib("hat.sixteenths").humanize(0.2))
            .play("*", "main")
            .play("break", "-")
            .gain(-10.0)
            .pan(0.15),
        track("open_hat", hat(true, 0.6))
            .pat("main", lib("hat.offbeat"))
            .play("drop", "main")
            .play("build", "main")
            .gain(-11.0)
            .pan(-0.1)
            .sidechain(0.3),
        track("acid", Instrument::Synth(synth(SynthPreset::Acid)))
            .pat("main", lib(&acid))
            .play("drop", "main")
            .play("break", "main")
            .gain(-6.0)
            .sends(0.1, 0.25)
            .sidechain(0.4)
            .auto(lfo(Param::Cutoff, Some("drop"), 8.0, 0.22, 0.42 + 0.08 * i))
            .auto(ramp(Param::Cutoff, "break", 0.18, 0.45, Curve::Exp)),
        track(
            "pad",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.45),
                ..synth(SynthPreset::Pad)
            }),
        )
        .pat("main", notes(&format!("{chords} _ _ _"), 1).gate(0.95))
        .play("break", "main")
        .play("drop", "main")
        .play("intro", "main")
        .gain(-6.0)
        .sends(0.45, 0.0)
        .sidechain(0.6),
        track("ride", Instrument::Ride(RideParams::default()))
            .pat("main", lib("hat.eighths"))
            .play("drop", "main")
            .gain(-20.0)
            .pan(-0.25),
        track("crash", Instrument::Crash(CrashParams::default()))
            .pat("main", once(16))
            .play("drop", "main")
            .gain(-14.0)
            .sends(0.2, 0.0),
    ];
    c.optional("ride", 0.55);
    c.optional("open_hat", 0.3);
    tracks.extend(transitions(8));
    song(edm_sections(8, 8, 16, 8, 8), EDM_ARR, 0.0, tracks)
}

fn techno_dark(c: &mut Ctx) -> Song {
    let stab = c.pick(&["1:min", "1:5", "1+2+5"]).to_string();
    let tune = c.range(44.0, 48.0);
    let mut tracks = vec![
        track("kick", kick(tune, 0.65, 0.45))
            .pat("main", lib("kick.four_on_floor"))
            .play("*", "main")
            .play("break", "-")
            .gain(-3.0),
        track(
            "rumble",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.3),
                drive: Some(0.5),
                ..synth(SynthPreset::Sub)
            }),
        )
        .pat(
            "main",
            notes(". 1 1 . . 1 1 . . 1 1 . . 1 1 .", 16).gate(0.6),
        )
        .play("drop", "main")
        .play("build", "main")
        .sidechain(0.9)
        .sends(0.35, 0.0)
        .gain(-3.0),
        track(
            "ride",
            Instrument::Ride(RideParams {
                tone: 0.3,
                ..Default::default()
            }),
        )
        .pat("main", lib("hat.offbeat"))
        .play("drop", "main")
        .play("build", "main")
        .gain(-15.0)
        .pan(0.2),
        track("hat", hat(false, 0.4))
            .pat("main", lib("hat.sixteenths_drive").prob(0.9))
            .play("*", "main")
            .play("break", "-")
            .gain(-12.0)
            .pan(-0.15),
        track(
            "metal",
            Instrument::Perc(PercParams {
                kind: PercKind::Cowbell,
                pitch: -5.0,
                decay: 0.6,
            }),
        )
        .pat("main", lib("perc.tresillo"))
        .play("drop", "main")
        .gain(-16.0)
        .sends(0.2, 0.35)
        .fx(Effect::Crush {
            bits: 6.0,
            rate: 3.0,
            mix: 0.6,
        }),
        track(
            "snare",
            Instrument::Snare(SnareParams {
                tone: 0.2,
                decay: 0.3,
                snap: 0.3,
                ..Default::default()
            }),
        )
        .pat("main", lib("snare.backbeat"))
        .play("drop", "main")
        .gain(-8.0)
        .sends(0.4, 0.0),
        track(
            "stab",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.4),
                ..synth(SynthPreset::Stab)
            }),
        )
        .pat(
            "main",
            notes(&format!(". . . {stab} . . . . . . {stab} . . . . ."), 16),
        )
        .play("drop", "main")
        .play("break", "main")
        .gain(-8.0)
        .sends(0.35, 0.4)
        .auto(lfo(Param::Cutoff, None, 16.0, 0.3, 0.55)),
        track(
            "drone",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.38),
                resonance: Some(0.3),
                ..synth(SynthPreset::Pad)
            }),
        )
        .pat("main", notes("1+5 _ _ _ 1+2 _ _ _", 1).gate(0.98).octave(2))
        .play("*", "main")
        .gain(-9.0)
        .sends(0.5, 0.0)
        .sidechain(0.5),
    ];
    c.optional("metal", 0.4);
    c.optional("ride", 0.5);
    tracks.extend(transitions(8));
    song(edm_sections(16, 8, 16, 8, 8), EDM_ARR, 0.0, tracks)
}

fn techno_minimal(c: &mut Ctx) -> Song {
    let bass = c.pick(&["bass.minimal", "bass.offbeat"]).to_string();
    let blip = c
        .pick(&[
            ". . 5 . . . . 1' . . . . 3 . . .",
            ". 1' . . 5 . . . . . 1' . . 7 . .",
            "5 . . . . 3 . . . . . . 1' . . .",
        ])
        .to_string();
    let tracks = vec![
        track("kick", kick(54.0, 0.32, 0.15))
            .pat("main", lib("kick.four_on_floor"))
            .play("*", "main")
            .play("break", "-")
            .gain(-3.0),
        track(
            "rim",
            Instrument::Perc(PercParams {
                kind: PercKind::Rim,
                ..Default::default()
            }),
        )
        .pat("main", lib("perc.rim_syncopated").humanize(0.3))
        .play("*", "main")
        .gain(-14.0)
        .sends(0.1, 0.3)
        .pan(0.2),
        track("hat", hat(false, 0.7))
            .pat("main", lib("hat.offbeat"))
            .play("*", "main")
            .play("intro", "-")
            .gain(-11.0),
        track(
            "shaker",
            Instrument::Perc(PercParams {
                kind: PercKind::Shaker,
                ..Default::default()
            }),
        )
        .pat("main", lib("perc.shaker").humanize(0.4))
        .play("drop", "main")
        .play("break", "main")
        .gain(-15.0)
        .pan(-0.3),
        track(
            "clap",
            Instrument::Clap(ClapParams {
                claps: 2,
                decay: 0.15,
                ..Default::default()
            }),
        )
        .pat("main", steps("............x..."))
        .play("drop", "main")
        .gain(-12.0)
        .sends(0.35, 0.0),
        track(
            "bass",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.3),
                resonance: Some(0.35),
                decay: Some(0.15),
                sustain: Some(0.2),
                ..synth(SynthPreset::Bass)
            }),
        )
        .pat("main", lib(&bass))
        .play("build", "main")
        .play("drop", "main")
        .play("outro", "main")
        .sidechain(0.5)
        .gain(-1.0)
        .auto(lfo(Param::Cutoff, Some("drop"), 4.0, 0.26, 0.38)),
        track("blip", Instrument::Synth(synth(SynthPreset::Arp)))
            .pat("main", notes(&blip, 16).gate(0.3))
            .play("drop", "main")
            .play("break", "main")
            .gain(-11.0)
            .sends(0.2, 0.5),
    ];
    c.optional("shaker", 0.35);
    song(
        edm_sections(8, 8, 24, 8, 8),
        &["intro", "build", "drop", "break", "drop", "outro"],
        0.2,
        tracks,
    )
}

fn house(c: &mut Ctx) -> Song {
    let prog = c
        .pick(&[
            "1:min7 4:min7 6,:maj7 5,:min7",
            "1:min9 6,:maj7 4:min7 5,:min7",
            "1:min7 3:maj7 4:min7 5,:7",
        ])
        .to_string();
    let p: Vec<&str> = prog.split(' ').collect();
    let alt = format!("<{}>", p.join(" "));
    let stab = format!(". . {alt} . . . {alt} . . {alt} . . . . {alt} .");
    let roots: Vec<String> = p
        .iter()
        .map(|c| c.split(':').next().unwrap_or("1").to_string())
        .collect();
    let r = format!("<{}>", roots.join(" "));
    let up = format!(
        "<{}>",
        roots
            .iter()
            .map(|d| octave_up(d))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let bass = format!("{r} . . {up} . . {r} . . {r} . . . {up} . .");
    let tracks = vec![
        track("kick", kick(52.0, 0.4, 0.2))
            .pat("main", lib("kick.four_on_floor"))
            .play("*", "main")
            .play("break", "-")
            .gain(-3.0),
        track("clap", Instrument::Clap(ClapParams::default()))
            .pat("main", lib("clap.house"))
            .play("drop", "main")
            .play("build", "main")
            .gain(-5.0)
            .sends(0.3, 0.0),
        track("open_hat", hat(true, 0.55))
            .pat("main", lib("hat.offbeat"))
            .play("*", "main")
            .play("intro", "-")
            .gain(-10.0)
            .sidechain(0.3),
        track(
            "shaker",
            Instrument::Perc(PercParams {
                kind: PercKind::Shaker,
                ..Default::default()
            }),
        )
        .pat("main", lib("perc.shaker").humanize(0.3))
        .play("*", "main")
        .gain(-16.0)
        .pan(0.3),
        track(
            "bass",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.34),
                ..synth(SynthPreset::Bass)
            }),
        )
        .pat("main", notes(&bass, 16).gate(0.6))
        .play("build", "main")
        .play("drop", "main")
        .play("outro", "main")
        .sidechain(0.7)
        .gain(-1.0),
        track(
            "chords",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.62),
                decay: Some(0.5),
                ..synth(SynthPreset::Keys)
            }),
        )
        .pat("main", notes(&stab, 16).gate(0.5))
        .play("drop", "main")
        .play("break", "main")
        .play("build", "main")
        .gain(-7.0)
        .sends(0.3, 0.2)
        .sidechain(0.5),
        track(
            "pad",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.5),
                ..synth(SynthPreset::Pad)
            }),
        )
        .pat("main", notes(&p.join(" "), 1).gate(0.98))
        .play("break", "main")
        .play("intro", "main")
        .gain(-8.0)
        .sends(0.5, 0.0),
        track(
            "rim",
            Instrument::Perc(PercParams {
                kind: PercKind::Rim,
                ..Default::default()
            }),
        )
        .pat("main", lib("perc.clave_son").humanize(0.3))
        .play("drop", "main")
        .gain(-14.0)
        .pan(-0.3)
        .sends(0.2, 0.2),
    ];
    c.optional("rim", 0.5);
    c.optional("shaker", 0.3);
    let mut tracks = tracks;
    tracks.extend(transitions(8));
    song(edm_sections(8, 8, 16, 8, 8), EDM_ARR, 0.15, tracks)
}

fn lofi_chill(c: &mut Ctx) -> Song {
    let prog = c
        .pick(&[
            "2:sev 5,:sev 1:sev 6,:sev",
            "1:sev 6,:sev 2:sev 5,:sev",
            "4:sev 3:sev 2:sev 1:sev",
        ])
        .to_string();
    let roots: Vec<String> = prog
        .split(' ')
        .map(|c| c.split(':').next().unwrap_or("1").to_string())
        .collect();
    let r = format!("<{}>", roots.join(" "));
    let melody = c
        .pick(&[
            "5 . . 3 . . 2 . 1 . . . . . . .",
            ". . 3 . 5 . . 6 . 5 . 3 . . 2 .",
            "1' . . . 6 . 5 . . . 3 . . . . .",
        ])
        .to_string();
    let tracks = vec![
        track("kick", kick(56.0, 0.35, 0.1))
            .pat("main", lib("kick.boom_bap").humanize(0.3))
            .play("*", "main")
            .play("intro", "-")
            .play("break", "-")
            .gain(-5.0)
            .fx(Effect::Lowpass {
                cutoff: 0.72,
                resonance: 0.0,
            }),
        track(
            "snare",
            Instrument::Snare(SnareParams {
                tone: 0.35,
                decay: 0.16,
                snap: 0.3,
                ..Default::default()
            }),
        )
        .pat("main", lib("snare.boom_bap").humanize(0.4))
        .play("*", "main")
        .play("intro", "-")
        .play("break", "-")
        .gain(-5.0)
        .sends(0.2, 0.0)
        .fx(Effect::Lowpass {
            cutoff: 0.78,
            resonance: 0.0,
        }),
        track("hat", hat(false, 0.3))
            .pat("main", lib("hat.shuffle").humanize(0.5).vel(0.8))
            .play("*", "main")
            .play("intro", "-")
            .gain(-5.0)
            .pan(0.2)
            .fx(Effect::Lowpass {
                cutoff: 0.92,
                resonance: 0.0,
            }),
        track(
            "keys",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.62),
                fm_index: Some(1.1),
                ..synth(SynthPreset::Keys)
            }),
        )
        .pat("main", notes(&prog, 1).gate(0.9).humanize(0.3))
        .play("*", "main")
        .gain(-6.0)
        .sends(0.25, 0.0)
        .fx(Effect::Chorus {
            rate: 0.5,
            depth: 0.4,
            mix: 0.4,
        })
        .fx(Effect::Crush {
            bits: 11.0,
            rate: 2.0,
            mix: 0.5,
        }),
        track(
            "bass",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.3),
                sub: Some(0.8),
                osc: Some(crate::dsp::osc::Wave::Triangle),
                ..synth(SynthPreset::Bass)
            }),
        )
        .pat(
            "main",
            notes(&format!("{r} . . . . . {r} . . . . . . . {r} ."), 16)
                .gate(0.8)
                .humanize(0.2),
        )
        .play("*", "main")
        .play("intro", "-")
        .gain(-4.0),
        track(
            "melody",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.55),
                ..synth(SynthPreset::Bell)
            }),
        )
        .pat("main", notes(&melody, 16).humanize(0.4).octave(4))
        .play("main", "-,main")
        .play("break", "main")
        .gain(-8.0)
        .sends(0.4, 0.35),
        track(
            "vinyl",
            Instrument::Perc(PercParams {
                kind: PercKind::Snap,
                pitch: 12.0,
                decay: 0.3,
            }),
        )
        .pat("main", steps("1.1.1.1.1.1.1.1.").prob(0.35))
        .play("*", "main")
        .gain(3.0)
        .fx(Effect::Highpass {
            cutoff: 0.72,
            resonance: 0.0,
        }),
    ];
    c.optional("melody", 0.25);
    let secs = sections(&[
        ("intro", SectionKind::Intro, 4),
        ("main", SectionKind::Main, 16),
        ("break", SectionKind::Break, 8),
        ("outro", SectionKind::Outro, 4),
    ]);
    song(
        secs,
        &["intro", "main", "break", "main", "outro"],
        0.55,
        tracks,
    )
}

fn ambient_cinematic(c: &mut Ctx) -> Song {
    let prog = c
        .pick(&[
            "1:tri _ 6,:tri _ 3:tri _ 7,:tri _",
            "1:sus2 _ 4:tri _ 6,:tri _ 5,:tri _",
            "1:tri _ _ _ 6,:tri _ 4:tri _",
        ])
        .to_string();
    let bells = c.pick(&["melody.bells_sparse", "arp.up"]).to_string();
    let mut s = song(
        sections(&[
            ("intro", SectionKind::Intro, 8),
            ("verse", SectionKind::Verse, 16),
            ("build", SectionKind::Build, 8),
            ("chorus", SectionKind::Chorus, 16),
            ("outro", SectionKind::Outro, 8),
        ]),
        &[],
        0.0,
        vec![
            track(
                "pad",
                Instrument::Synth(SynthPatch {
                    attack: Some(2.5),
                    release: Some(3.0),
                    cutoff: Some(0.5),
                    ..synth(SynthPreset::Pad)
                }),
            )
            .pat("main", notes(&prog, 1).gate(0.98))
            .play("*", "main")
            .gain(-3.0)
            .sends(0.7, 0.1)
            .auto(ramp(Param::Cutoff, "build", 0.45, 0.65, Curve::Smooth)),
            track(
                "strings",
                Instrument::Synth(SynthPatch {
                    attack: Some(1.5),
                    release: Some(2.5),
                    cutoff: Some(0.62),
                    vibrato: Some(0.06),
                    ..synth(SynthPreset::Supersaw)
                }),
            )
            .pat(
                "main",
                notes(&prog.replace(":tri", "").replace(":sus2", ""), 1)
                    .gate(0.98)
                    .octave(4),
            )
            .play("chorus", "main")
            .play("build", "main")
            .gain(-6.0)
            .sends(0.6, 0.0),
            track(
                "sub",
                Instrument::Synth(SynthPatch {
                    attack: Some(0.6),
                    sustain: Some(1.0),
                    release: Some(1.5),
                    drive: Some(0.1),
                    ..synth(SynthPreset::Sub)
                }),
            )
            .pat(
                "main",
                notes(&prog.replace(":tri", "").replace(":sus2", ""), 1).gate(0.98),
            )
            .play("verse", "main")
            .play("chorus", "main")
            .play("build", "main")
            .gain(-6.0),
            track("bells", Instrument::Synth(synth(SynthPreset::Bell)))
                .pat("main", lib(&bells).prob(0.8))
                .play("verse", "main")
                .play("chorus", "main")
                .play("outro", "main")
                .gain(-9.0)
                .sends(0.6, 0.5),
            track(
                "drum",
                Instrument::Tom(TomParams {
                    tune: 70.0,
                    decay: 0.8,
                    pitch: 4.0,
                }),
            )
            .pat("main", steps("x.......x...x..."))
            .play("chorus", "main")
            .gain(-6.0)
            .sends(0.5, 0.0),
            track("pulse", kick(45.0, 0.8, 0.1))
                .pat("main", lib("kick.half_time"))
                .play("chorus", "main")
                .play("build", "main")
                .gain(-5.0)
                .sends(0.3, 0.0),
            track("riser", sfx(SfxKind::Riser))
                .pat("main", swell(2, 6, 8))
                .play("build", "main")
                .gain(-13.0)
                .sends(0.5, 0.0),
            track("impact", sfx(SfxKind::Impact))
                .pat("main", swell(0, 3, 64))
                .play("chorus", "main")
                .play("verse", "main")
                .gain(-6.0)
                .sends(0.6, 0.0),
        ],
    );
    c.optional("drum", 0.45);
    c.optional("pulse", 0.6);
    s.master.lufs = -16.0;
    s.master.reverb_size = 0.92;
    s.master.delay_time = "1/4d".into();
    s.master.delay_feedback = 0.5;
    s
}

fn dnb(c: &mut Ctx) -> Song {
    let bass = c
        .pick(&[
            "1 _ _ 6, | 1 _ 4, 5,",
            "1 _ 3 _ | 6, _ 7, _",
            "1 _ _ _ | 4, _ 5, _",
        ])
        .to_string();
    let pads = c
        .pick(&["chords.minor_epic", "chords.minor_dark"])
        .to_string();
    let mut tracks = vec![
        track("kick", kick(55.0, 0.3, 0.3))
            .pat("main", lib("kick.dnb_two_step"))
            .play("drop", "main")
            .play("outro", "main")
            .gain(-3.0),
        track(
            "snare",
            Instrument::Snare(SnareParams {
                tune: 200.0,
                tone: 0.45,
                decay: 0.18,
                snap: 0.75,
            }),
        )
        .pat("main", lib("snare.dnb"))
        .pat("roll", lib("snare.build_roll"))
        .play("drop", "main")
        .play("build", "roll")
        .play("outro", "main")
        .gain(-5.0)
        .sends(0.2, 0.0),
        track("hat", hat(false, 0.7))
            .pat("main", lib("hat.dnb").humanize(0.3))
            .play("*", "main")
            .play("break", "-")
            .gain(-11.0)
            .pan(0.2),
        track("ride", Instrument::Ride(RideParams::default()))
            .pat("main", lib("perc.ride"))
            .play("drop", "main")
            .gain(-16.0)
            .pan(-0.25),
        track("reese", Instrument::Synth(synth(SynthPreset::Reese)))
            .pat("main", notes(&bass, 4).gate(0.95))
            .play("drop", "main")
            .play("outro", "main")
            .gain(-5.0)
            .sidechain(0.35)
            .auto(lfo(Param::Cutoff, Some("drop"), 2.0, 0.35, 0.5)),
        track(
            "pad",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.55),
                ..synth(SynthPreset::Pad)
            }),
        )
        .pat("main", lib(&pads))
        .play("*", "main")
        .gain(-7.0)
        .sends(0.6, 0.0)
        .sidechain(0.3),
        track("arp", Instrument::Synth(synth(SynthPreset::Pluck)))
            .pat("main", lib("arp.updown").vel(0.7))
            .play("break", "main")
            .play("drop", "main")
            .gain(-11.0)
            .sends(0.3, 0.4),
        track("crash", Instrument::Crash(CrashParams::default()))
            .pat("main", once(16))
            .play("drop", "main")
            .gain(-14.0),
    ];
    c.optional("ride", 0.5);
    c.optional("arp", 0.4);
    tracks.extend(transitions(8));
    song(edm_sections(16, 8, 32, 16, 16), EDM_ARR, 0.0, tracks)
}

fn trap(c: &mut Ctx) -> Song {
    let melody = c
        .pick(&[
            "5 . . 3 . . 1 . 7, . . 1 . . 3 .",
            "1' . . 7 . . 5 . 6 . . 5 . . 3 .",
            "3 . 5 . . . 1' . 7 . 5 . . . . .",
        ])
        .to_string();
    let bass = c.pick(&["bass.808_trap", "bass.808_bounce"]).to_string();
    let tracks = vec![
        track("kick", kick(50.0, 0.35, 0.3))
            .pat("main", lib("kick.trap"))
            .play("verse", "main")
            .play("chorus", "main")
            .gain(-3.0),
        track("808", Instrument::Synth(synth(SynthPreset::Sub)))
            .pat("main", lib(&bass))
            .play("verse", "main")
            .play("chorus", "main")
            .gain(-1.0),
        track(
            "clap",
            Instrument::Clap(ClapParams {
                tone: 1500.0,
                ..Default::default()
            }),
        )
        .pat("main", lib("snare.half_time"))
        .play("verse", "main")
        .play("chorus", "main")
        .gain(-6.0)
        .sends(0.25, 0.0),
        track("hat", hat(false, 0.75))
            .pat("main", lib("hat.trap_rolls").vel(0.75).humanize(0.2))
            .pat("simple", lib("hat.eighths"))
            .play("verse", "simple")
            .play("chorus", "main")
            .play("intro", "simple")
            .gain(-10.0)
            .pan(0.15),
        track("open_hat", hat(true, 0.5))
            .pat("main", steps("..............x."))
            .play("chorus", "main")
            .gain(-16.0)
            .pan(-0.2),
        track(
            "bell",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.7),
                ..synth(SynthPreset::Bell)
            }),
        )
        .pat("main", notes(&melody, 16).octave(4))
        .play("*", "main")
        .gain(-10.0)
        .sends(0.4, 0.3),
        track(
            "pad",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.4),
                ..synth(SynthPreset::Pad)
            }),
        )
        .pat("main", lib("chords.minor_dark"))
        .play("chorus", "main")
        .play("intro", "main")
        .gain(-10.0)
        .sends(0.5, 0.0),
    ];
    c.optional("open_hat", 0.4);
    c.optional("pad", 0.3);
    song(
        sections(&[
            ("intro", SectionKind::Intro, 4),
            ("verse", SectionKind::Verse, 16),
            ("chorus", SectionKind::Chorus, 16),
            ("outro", SectionKind::Outro, 4),
        ]),
        &["intro", "verse", "chorus", "verse", "chorus", "outro"],
        0.0,
        tracks,
    )
}

fn pop_corporate(c: &mut Ctx) -> Song {
    let prog = *c.pick::<[&str; 4]>(&[
        &["1", "5,", "6,", "4,"],
        &["6,", "4,", "1", "5,"],
        &["1", "6,", "4,", "5,"],
    ]);
    let chord_alt = format!(
        "<{}>",
        prog.iter()
            .map(|d| format!("{d}:tri"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let root_alt = format!("<{}>", prog.join(" "));
    let arp = prog
        .iter()
        .map(|d| {
            let deg: i32 = d.trim_end_matches(',').parse().unwrap_or(1);
            let sh = if d.ends_with(',') { "," } else { "" };
            format!("{deg}{sh} {}{sh} {}{sh} {}{sh}", deg + 2, deg + 4, deg + 7)
        })
        .collect::<Vec<_>>();
    let arp_line = format!("<[{}] [{}] [{}] [{}]>", arp[0], arp[1], arp[2], arp[3]);
    let tracks = vec![
        track("kick", kick(55.0, 0.35, 0.1))
            .pat("main", lib("kick.four_on_floor"))
            .pat("verse", lib("kick.breakbeat"))
            .play("chorus", "main")
            .play("verse", "verse")
            .play("bridge", "verse")
            .gain(-3.0),
        track(
            "clap",
            Instrument::Clap(ClapParams {
                tone: 1400.0,
                ..Default::default()
            }),
        )
        .pat("main", lib("snare.backbeat"))
        .play("verse", "main")
        .play("chorus", "main")
        .gain(-7.0)
        .sends(0.3, 0.0),
        track(
            "shaker",
            Instrument::Perc(PercParams {
                kind: PercKind::Shaker,
                ..Default::default()
            }),
        )
        .pat("main", lib("perc.shaker").humanize(0.3))
        .play("*", "main")
        .play("intro", "-")
        .gain(-15.0)
        .pan(0.3),
        track("hat", hat(true, 0.65))
            .pat("main", lib("hat.offbeat"))
            .play("chorus", "main")
            .gain(-15.0)
            .pan(-0.2),
        track(
            "bass",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.38),
                ..synth(SynthPreset::Bass)
            }),
        )
        .pat("main", notes(&format!("{root_alt}*8"), 8).gate(0.7))
        .play("verse", "main")
        .play("chorus", "main")
        .play("bridge", "main")
        .sidechain(0.4)
        .gain(-4.0),
        track(
            "piano",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.7),
                ..synth(SynthPreset::Keys)
            }),
        )
        .pat(
            "main",
            notes(&format!("{chord_alt} . . {chord_alt} . . {chord_alt} ."), 8).gate(0.8),
        )
        .play("*", "main")
        .gain(-7.0)
        .sends(0.3, 0.0),
        track("pluck", Instrument::Synth(synth(SynthPreset::Pluck)))
            .pat(
                "main",
                notes(&format!("{arp_line} {arp_line} {arp_line} {arp_line}"), 4).vel(0.75),
            )
            .play("chorus", "main")
            .play("bridge", "main")
            .gain(-11.0)
            .sends(0.25, 0.4)
            .sidechain(0.3),
        track(
            "bells",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.8),
                ..synth(SynthPreset::Bell)
            }),
        )
        .pat("main", lib("melody.pentatonic_hook").octave(5))
        .play("chorus", "-,main")
        .gain(-11.0)
        .sends(0.4, 0.3),
        track("crash", Instrument::Crash(CrashParams::default()))
            .pat("main", once(8))
            .play("chorus", "main")
            .gain(-15.0),
    ];
    c.optional("bells", 0.4);
    c.optional("hat", 0.3);
    song(
        sections(&[
            ("intro", SectionKind::Intro, 4),
            ("verse", SectionKind::Verse, 8),
            ("chorus", SectionKind::Chorus, 8),
            ("bridge", SectionKind::Bridge, 8),
            ("outro", SectionKind::Outro, 4),
        ]),
        &[
            "intro", "verse", "chorus", "verse", "chorus", "bridge", "chorus", "outro",
        ],
        0.0,
        tracks,
    )
}

fn synthwave(c: &mut Ctx) -> Song {
    let prog = *c.pick::<[&str; 4]>(&[
        &["1", "6,", "3", "7,"],
        &["1", "4", "6,", "5,"],
        &["6,", "4,", "1", "5,"],
    ]);
    let chord_alt = format!(
        "<{}>",
        prog.iter()
            .map(|d| format!("{d}:tri"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let r = format!("<{}>", prog.join(" "));
    let up = format!(
        "<{}>",
        prog.iter()
            .map(|d| octave_up(d))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let bass = format!("{r} {up} {r} {up} {r} {up} {r} {up}");
    let arp = prog
        .iter()
        .map(|d| {
            let deg: i32 = d.trim_end_matches(',').parse().unwrap_or(1);
            format!("{deg} {} {} {}'", deg + 2, deg + 4, deg)
        })
        .collect::<Vec<_>>();
    let arp_line = format!("<[{}]>", arp.join("] ["));
    let tracks = vec![
        track("kick", kick(52.0, 0.4, 0.2))
            .pat("main", lib("kick.synthwave"))
            .play("verse", "main")
            .play("chorus", "main")
            .play("outro", "main")
            .gain(-3.0),
        track(
            "snare",
            Instrument::Snare(SnareParams {
                tune: 170.0,
                tone: 0.35,
                decay: 0.25,
                snap: 0.5,
            }),
        )
        .pat("main", lib("snare.backbeat"))
        .play("verse", "main")
        .play("chorus", "main")
        .gain(-5.0)
        .sends(0.6, 0.0)
        .fx(Effect::Reverb {
            size: 0.5,
            damp: 0.6,
            mix: 0.3,
        }),
        track("hat", hat(false, 0.55))
            .pat("main", lib("hat.eighths"))
            .play("*", "main")
            .play("intro", "-")
            .gain(-11.0)
            .pan(0.2),
        track(
            "bass",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.4),
                ..synth(SynthPreset::Bass)
            }),
        )
        .pat("main", notes(&bass, 8).gate(0.6))
        .play("verse", "main")
        .play("chorus", "main")
        .play("break", "main")
        .sidechain(0.5)
        .gain(-5.0),
        track("arp", Instrument::Synth(synth(SynthPreset::Arp)))
            .pat(
                "main",
                notes(&format!("{arp_line} {arp_line} {arp_line} {arp_line}"), 4).vel(0.75),
            )
            .play("*", "main")
            .gain(-11.0)
            .sends(0.2, 0.45)
            .sidechain(0.3),
        track(
            "pad",
            Instrument::Synth(SynthPatch {
                cutoff: Some(0.55),
                ..synth(SynthPreset::Supersaw)
            }),
        )
        .pat("main", notes(&format!("{chord_alt} _ _ _"), 4).gate(0.97))
        .play("*", "main")
        .gain(-6.0)
        .sends(0.5, 0.0)
        .sidechain(0.6)
        .fx(Effect::Chorus {
            rate: 0.3,
            depth: 0.6,
            mix: 0.4,
        }),
        track("lead", Instrument::Synth(synth(SynthPreset::Lead)))
            .pat("main", lib("melody.pentatonic_hook").gate(0.9))
            .play("chorus", "main")
            .gain(-10.0)
            .sends(0.35, 0.4),
        track(
            "tom",
            Instrument::Tom(TomParams {
                tune: 90.0,
                decay: 0.4,
                pitch: 9.0,
            }),
        )
        .pat(
            "main",
            steps("................|................|................|..........x.x.xx"),
        )
        .play("verse", "main")
        .gain(-8.0)
        .sends(0.5, 0.0),
    ];
    c.optional("lead", 0.35);
    c.optional("tom", 0.5);
    let mut tracks = tracks;
    tracks.push(
        track("crash", Instrument::Crash(CrashParams::default()))
            .pat("main", once(16))
            .play("chorus", "main")
            .gain(-15.0),
    );
    song(
        sections(&[
            ("intro", SectionKind::Intro, 8),
            ("verse", SectionKind::Verse, 16),
            ("chorus", SectionKind::Chorus, 16),
            ("break", SectionKind::Break, 8),
            ("outro", SectionKind::Outro, 8),
        ]),
        &["intro", "verse", "chorus", "break", "chorus", "outro"],
        0.0,
        tracks,
    )
}
