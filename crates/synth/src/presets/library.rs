//! Named, reusable patterns. Reference them from a song with `{"lib": "kick.four_on_floor"}`
//! (other pattern fields override the library values).

use crate::song::Pattern;

pub struct LibEntry {
    pub name: &'static str,
    pub description: &'static str,
    steps: Option<&'static str>,
    notes: Option<&'static str>,
    grid: u32,
    gate: Option<f32>,
    note: Option<&'static str>,
}

const fn s(name: &'static str, description: &'static str, steps: &'static str) -> LibEntry {
    LibEntry {
        name,
        description,
        steps: Some(steps),
        notes: None,
        grid: 16,
        gate: None,
        note: None,
    }
}

const fn n(
    name: &'static str,
    description: &'static str,
    notes: &'static str,
    grid: u32,
) -> LibEntry {
    LibEntry {
        name,
        description,
        steps: None,
        notes: Some(notes),
        grid,
        gate: None,
        note: None,
    }
}

const fn ng(
    name: &'static str,
    description: &'static str,
    notes: &'static str,
    grid: u32,
    gate: f32,
) -> LibEntry {
    LibEntry {
        name,
        description,
        steps: None,
        notes: Some(notes),
        grid,
        gate: Some(gate),
        note: None,
    }
}

const fn sn(
    name: &'static str,
    description: &'static str,
    steps: &'static str,
    note: &'static str,
) -> LibEntry {
    LibEntry {
        name,
        description,
        steps: Some(steps),
        notes: None,
        grid: 16,
        gate: Some(0.5),
        note: Some(note),
    }
}

pub static LIBRARY: &[LibEntry] = &[
    // Kicks
    s(
        "kick.four_on_floor",
        "Kick on every beat (techno, house, pop)",
        "x...x...x...x...",
    ),
    s(
        "kick.four_with_ghost",
        "Four on the floor with a ghost before beat 4",
        "x...x...x...x.o.",
    ),
    s("kick.boom_bap", "Hip-hop / lo-fi kick", "x......x.x......"),
    s("kick.trap", "Trap kick, half-time feel", "x......x..x....."),
    s(
        "kick.dnb_two_step",
        "Drum & bass two-step over two bars",
        "x.........x.....|..x.......x.....",
    ),
    s(
        "kick.breakbeat",
        "Syncopated breakbeat kick",
        "x.....x...x.....",
    ),
    s("kick.synthwave", "Driving 80s kick", "x...x...x...x.x."),
    s(
        "kick.half_time",
        "Kick on beat 1 only (half-time / ambient pulse)",
        "x...............",
    ),
    // Snares & claps
    s(
        "snare.backbeat",
        "Snare/clap on beats 2 and 4",
        "....x.......x...",
    ),
    s(
        "snare.half_time",
        "Snare on beat 3 (trap, half-time)",
        "........x.......",
    ),
    s(
        "snare.dnb",
        "Drum & bass snare with ghost notes",
        "....x..o....x...|....x.......x.o.",
    ),
    s(
        "snare.boom_bap",
        "Lazy backbeat with a ghost",
        "....x......o.x..",
    ),
    s(
        "clap.house",
        "Clap on 2 and 4 with a late extra",
        "....x.......x..o",
    ),
    s(
        "snare.build_roll",
        "Snare roll accelerating over 4 bars",
        "x...x...x...x...|x.x.x.x.x.x.x.x.|xxxxxxxxxxxxxxxx|xxxxxxxxXXXXXXXX",
    ),
    // Hats
    s(
        "hat.offbeat",
        "Hat on the off-beats (classic open hat)",
        "..x...x...x...x.",
    ),
    s("hat.eighths", "Straight eighth notes", "x.x.x.x.x.x.x.x."),
    s(
        "hat.sixteenths",
        "Sixteenths with accents on the beat",
        "x5x5x5x5x5x5x5x5",
    ),
    s(
        "hat.sixteenths_drive",
        "Driving sixteenths, accented off-beats",
        "5x5X5x5X5x5X5x5X",
    ),
    s(
        "hat.shuffle",
        "Lazy shuffled eighths with ghosts",
        "x.oxx.o.x.oxx.o.",
    ),
    s("hat.dnb", "Busy drum & bass hats", "x.x.x.xxx.x.x.xo"),
    n(
        "hat.trap_rolls",
        "Trap hats with triplet and 32nd rolls",
        "c4 c4 c4 c4 c4 c4 [c4 c4 c4] c4 c4 c4 c4 c4 [c4 c4 c4 c4] c4 [c4 c4] c4",
        16,
    ),
    // Percussion
    s(
        "perc.rim_syncopated",
        "Syncopated rim shots",
        "...x..x....x.x..",
    ),
    s("perc.shaker", "Sixteenth shaker", "4x4x4x4x4x4x4x4x"),
    s("perc.tresillo", "3-3-2 accent pattern", "e(3,8)"),
    s(
        "perc.clave_son",
        "Son clave over one bar",
        "x..x..x...x.x...",
    ),
    s(
        "perc.cowbell_offbeat",
        "Cowbell off-beat sixteenths",
        "..x...x.x...x...",
    ),
    s(
        "perc.ride",
        "Ride on the quarter notes with pickups",
        "x.o.x.o.x.o.x.oo",
    ),
    // Bass lines (scale degrees)
    sn(
        "bass.offbeat",
        "Bass on every off-beat eighth (techno/house)",
        "..x...x...x...x.",
        "1",
    ),
    sn(
        "bass.rolling",
        "Rolling sixteenths around the kick",
        ".xxx.xxx.xxx.xxx",
        "1",
    ),
    ng(
        "bass.acid_1",
        "Squelchy 303 line with slides and accents",
        "1 . 1' 1 . 1 3^ 5 1 . 1'! . 1 7, 1^ 1",
        16,
        0.6,
    ),
    ng(
        "bass.acid_2",
        "Acid line with octave jumps",
        "1! 1 . 1' . 1 1^ 3 . 1 1'! 1 . 5, 1^ 1",
        16,
        0.6,
    ),
    ng(
        "bass.acid_3",
        "Hypnotic acid riff",
        "1 1' 1 . 7,^ 1 . 1!^ 5 . 1 3 . 1'! 1 .",
        16,
        0.6,
    ),
    ng(
        "bass.house",
        "Bouncy house bass",
        "1 . . 1' . . 1 . . 1 . 5, . 1 . .",
        16,
        0.7,
    ),
    ng(
        "bass.minimal",
        "Sparse minimal bass",
        "1 . . 1 . . 3 . . . 1 . 5, . . .",
        16,
        0.5,
    ),
    ng(
        "bass.reese_long",
        "Long reese notes over two bars",
        "1 _ _ 6, | 1 _ 4, 5,",
        4,
        0.95,
    ),
    ng(
        "bass.808_trap",
        "808 with slides",
        "1 _ _ _ _ _ _ 1 _ _ 1^ 5, _ _ _ _",
        16,
        0.95,
    ),
    ng(
        "bass.808_bounce",
        "Bouncy 808 with a slide up",
        "1 _ _ 1 _ _ 1 _ 5,^ _ 1 _ _ _ 3^ _",
        16,
        0.95,
    ),
    ng(
        "bass.synthwave_octaves",
        "Eighth-note octave bass",
        "1 1' 1 1' 1 1' 1 1'",
        8,
        0.7,
    ),
    // Chords
    ng(
        "chords.minor_epic",
        "i - VI - III - VII (one chord per bar)",
        "1:tri 6,:tri 3:tri 7,:tri",
        1,
        0.98,
    ),
    ng(
        "chords.minor_dark",
        "i - iv - VI - v",
        "1:tri 4:tri 6,:tri 5,:tri",
        1,
        0.98,
    ),
    ng(
        "chords.pop",
        "I - V - vi - IV",
        "1:tri 5,:tri 6,:tri 4,:tri",
        1,
        0.98,
    ),
    ng(
        "chords.jazzy",
        "ii7 - V7 - Imaj7 - vi7 (lo-fi)",
        "2:sev 5,:sev 1:sev 6,:sev",
        1,
        0.98,
    ),
    ng(
        "chords.stab_offbeat",
        "Chord stab on the off-beats",
        ". . 1:min7 . . . 1:min7 . . 1:min7 . . . . 1:min7 .",
        16,
        0.4,
    ),
    // Melodic
    ng(
        "arp.up",
        "Ascending triad arpeggio",
        "1 3 5 1' 1 3 5 1' 1 3 5 1' 1 3 5 1'",
        16,
        0.6,
    ),
    ng(
        "arp.updown",
        "Up-down arpeggio",
        "1 3 5 1' 5 3 1 3 5 1' 3' 1' 5 3 1 5,",
        16,
        0.6,
    ),
    ng(
        "melody.pentatonic_hook",
        "Simple catchy hook",
        "5 . 3 . 1 . 3 5 . . 6 5 3 . . .",
        16,
        0.7,
    ),
    ng(
        "melody.bells_sparse",
        "Sparse bell notes",
        "5 . . . . . 3 . . . . . 1' . . .",
        16,
        0.5,
    ),
];

pub fn pattern(name: &str) -> Option<Pattern> {
    let e = LIBRARY.iter().find(|e| e.name == name)?;
    Some(Pattern {
        steps: e.steps.map(str::to_string),
        notes: e.notes.map(str::to_string),
        grid: if e.grid == 16 { None } else { Some(e.grid) },
        gate: e.gate,
        note: e.note.map(str::to_string),
        ..Default::default()
    })
}

/// `(name, description)` of every library pattern.
pub fn list() -> Vec<(&'static str, &'static str)> {
    LIBRARY.iter().map(|e| (e.name, e.description)).collect()
}
