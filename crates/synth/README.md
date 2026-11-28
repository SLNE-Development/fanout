# fanout-synth – music as code

`fanout-synth` writes background music from a small, text-friendly song description and renders it
offline to 48 kHz stereo WAV. Everything is synthesised (no samples, no licences, no network) and
**deterministic**: the same song (including its `seed`) always renders to the same bytes.

Typical workflow:

1. Start from a preset (`techno_driving`, `lofi_chill`, …) with tempo, key, length, intensity and a
   variation number. The result is a normal song description.
2. Edit it: change patterns, sounds, sections, automation.
3. Render: WAV (16/24-bit or float), optional per-track stems, and a **beat grid** (beat, bar and
   section times in ms) for beat-synced video cutting.

A song can be written as **JSON** or in the equivalent compact **text form** (one line per
item). Both describe exactly the same model.

---

## 1. Quick example (text form)

```text
song title="Night drive" bpm=128 key=E scale=minor seed=3
section intro 4
section drop 8
section outro 4
arrange intro drop outro

track kick kick tune=48 decay=0.5 drive=0.3 gain=-3
  pattern main lib=kick.four_on_floor
  play *=main

track hat hat tone=0.7 gain=-10
  pattern main steps="x5x5 X5x5 x5x5 X5x5" humanize=0.2
  play intro=- *=main

track clap clap gain=-5 reverb=0.3
  pattern main steps="....x.......x..."
  play drop=main

track acid synth preset=acid cutoff=0.3 gain=-6 sidechain=0.5 delay=0.25
  pattern a notes="1 . 1' 1 . 1 3^ 5 1 . 1'! . 1 7, 1^ 1"
  pattern b notes="1! 1 . <3 5> . 1 1^ 3 . 1 1'! 1 . 5, 1^ 1"
  play intro=a drop=a,a,a,b outro=a
  auto cutoff section=drop curve=exp points=0:0.22,8:0.5

track pad synth preset=pad gain=-8 reverb=0.5 sidechain=0.6
  pattern main notes="1:tri _ 6,:tri _" grid=1
  play drop=main outro=main
```

The same in JSON (abbreviated):

```json
{
  "version": 1, "title": "Night drive", "bpm": 128, "key": "E", "scale": "minor", "seed": 3,
  "sections": [{"kind": "intro", "bars": 4}, {"kind": "drop", "bars": 8}, {"kind": "outro", "bars": 4}],
  "arrangement": ["intro", "drop", "outro"],
  "tracks": [
    {"name": "kick", "instrument": {"type": "kick", "tune": 48, "decay": 0.5, "drive": 0.3}, "gain": -3,
     "patterns": {"main": {"lib": "kick.four_on_floor"}}, "play": {"*": "main"}},
    {"name": "acid", "instrument": {"type": "synth", "preset": "acid", "cutoff": 0.3},
     "gain": -6, "sidechain": 0.5, "delay": 0.25,
     "patterns": {"a": {"notes": "1 . 1' 1 . 1 3^ 5 1 . 1'! . 1 7, 1^ 1"}},
     "play": {"*": "a"},
     "automation": [{"param": "cutoff", "section": "drop", "curve": "exp", "points": [[0, 0.22], [8, 0.5]]}]}
  ]
}
```

---

## 2. Song

| field         | type            | default  | meaning |
|---------------|-----------------|----------|---------|
| `version`     | int             | 1        | format version |
| `title`       | string          | –        | free text |
| `bpm`         | number          | required | tempo 20..400; time signature is always 4/4 |
| `swing`       | 0..1            | 0        | delays every odd 16th (1 = full triplet shuffle; 0.5 = lazy hip-hop) |
| `key`         | string          | `A`      | key root: `C`, `F#`, `Eb`, `Bb` … |
| `scale`       | enum            | `minor`  | `major minor harmonic_minor melodic_minor dorian phrygian lydian mixolydian locrian pentatonic_major pentatonic_minor blues chromatic` |
| `seed`        | int             | 0        | seed for probabilities, humanize and noise |
| `sections`    | list            | required | `{name?, kind, bars}` |
| `arrangement` | list of names   | sections in order | order of sections; a section can repeat |
| `tracks`      | list            | required | see below |
| `master`      | object          | defaults | mix bus, see §8 |

**Sections.** `kind` is one of `intro verse build drop chorus break bridge main outro`. `name`
defaults to the kind; give names when you need two different sections of the same kind
(`drop_2`). Total length = sum of the arranged sections' bars; seconds = bars × 4 × 60 / bpm.

---

## 3. Tracks

| field        | default | meaning |
|--------------|---------|---------|
| `name`       | –       | unique name |
| `instrument` | –       | sound source, `{"type": …}` (§6) |
| `gain`       | 0       | dB (use negatives: -3 … -18) |
| `pan`        | 0       | -1 left … 1 right |
| `mute`       | false   | |
| `reverb`     | 0       | send to the shared reverb, 0..1 |
| `delay`      | 0       | send to the shared tempo-synced delay, 0..1 |
| `sidechain`  | 0       | ducking from all `kick` tracks ("pump"), 0..1 |
| `fx`         | []      | insert effects in order (§8) |
| `patterns`   | –       | map name → pattern (§4) |
| `play`       | {}      | which pattern plays in which section |
| `automation` | []      | parameter lanes (§7) |

**`play`** maps a *section key* to a pattern name, a list of names, or `-` (silent):

- key = section name (`drop_2`), base name (`drop` matches `drop_2`), section kind (`drop`), or `*`
  (everything else). The most specific key wins.
- a list (`"drop": ["a", "a", "a", "fill"]`, text: `drop=a,a,a,fill`) plays the patterns one after
  another and loops; `-` inside a list is one silent bar.
- sections without a matching key are silent. If `play` is empty, the track plays pattern `main`
  (or its only pattern) everywhere.

Patterns loop to fill their section and restart at each section start.

---

## 4. Patterns

A pattern has exactly one of `steps`, `notes` or `lib`, plus options:

| option      | default | meaning |
|-------------|---------|---------|
| `grid`      | 16      | steps per bar: 16 = 16th notes, 8 = 8ths, 4 = quarters, 1 = one step per bar |
| `gate`      | 0.8 synth / 1 drums | fraction of the step a note sounds |
| `vel`       | 1       | velocity multiplier |
| `octave`    | instrument default | octave for scale-degree notes |
| `transpose` | 0       | semitones |
| `prob`      | 1       | probability multiplier for every hit |
| `humanize`  | 0       | 0..1 random timing (±8 ms) and velocity variation (seeded) |
| `note`      | `1`     | pitch played by `steps` hits on melodic tracks (any pitch token, e.g. `1:min7`) |

Pattern length in bars = number of top-level steps / `grid`. A 16-step pattern at grid 16 is one
bar; 32 steps is two bars.

### 4.1 Step strings (`steps`) – drums and rhythms

One character per step:

| char | meaning |
|------|---------|
| `x`  | hit (velocity 0.8) |
| `X`  | accent (velocity 1.0, accent flag) |
| `o`  | ghost note (0.45) |
| `1`–`9` | hit with velocity 0.1–0.9 |
| `?`  | hit with 50 % probability |
| `_`  | hold: extends the previous hit (useful for SFX and synth notes) |
| `.` `-` `~` | rest |
| `|` and spaces | ignored – use them to group beats / bars |
| `e(k,n)` / `e(k,n,r)` | Euclidean rhythm: k hits spread over n steps, rotated by r |

Examples: `x...x...x...x...` four on the floor · `..x...x...x...x.` off-beat hat ·
`x5x5x5x5x5x5x5x5` 16ths with accents · `e(3,8) e(3,8)` tresillo twice · `x.x.x.x.|xxxxxxxx` (two
half-bars at grid 16).

### 4.2 Note mini-notation (`notes`) – melodies, bass lines, chords

Tokens separated by spaces; **each top-level token is one step** of the grid.

| syntax | meaning |
|--------|---------|
| `c3` `eb2` `f#4` | absolute note (`c4` = middle C = MIDI 60; `a1` = 55 Hz) |
| `1` … `7` (`8`, `9` …) | **scale degree** of the song key in the track octave (`1` = root, `8` = root an octave up) |
| `3b` `4#` | degree with accidental |
| `5,` `1'` | degree an octave down (`,`) or up (`'`); repeatable (`1''`) |
| `c3+e3+g3`, `1+3+5` | notes played together |
| `1:tri` `2:sev` | diatonic triad / seventh chord built on a degree (follows the scale) |
| `c3:min7` `5:maj` | chord with an explicit quality: `maj min dim aug sus2 sus4 5 7 maj7 min7 dim7 m7b5 6 min6 add9 madd9 maj9 min9` |
| `.` `~` `-` | rest |
| `_` | hold – extend the previous note by one step (ties) |
| `[a b c]` | subdivide one step into equal parts (`[c3 e3]` = two 32nds at grid 16; `[c4 c4 c4]` = a triplet) |
| `<a b c>` | alternate: one element per loop of the pattern (bar 1 `a`, bar 2 `b`, …) |
| `tok*3` | repeat a token or group as 3 separate steps |
| `!` | accent (louder, brighter on acid/synths) |
| `^` | slide / glide into the next note (legato on mono synths; 303 slide) |
| `?` `?0.3` | probability (default 0.5) |
| `@0.6` | velocity 0..1 (default 0.8) |

Modifiers go after the pitch in any order: `a1!^`, `5,?0.5@0.6`. Repeats come last: `1!*4`.

Examples:

```text
bass, one bar:   "1 . 1' 1 . 1 3^ 5 1 . 1'! . 1 7, 1^ 1"
4 chords, 1/bar: notes="1:tri 6,:tri 3:tri 7,:tri" grid=1
held pad chord:  notes="1:min7 _ _ _" grid=1           (4 bars)
chord per bar:   notes="<1:tri 5,:tri 6,:tri 4,:tri>*8" grid=8   (8ths, chord changes each bar)
trap hat roll:   "c4 c4 c4 c4 c4 c4 [c4 c4 c4] c4 c4 c4 c4 c4 [c4 c4 c4 c4] c4 [c4 c4] c4"
```

On drum tracks the pitch of a `notes` pattern re-tunes the drum relative to `c4` (`c4` = normal,
`c5` = an octave higher); use `steps` when pitch does not matter.

Mono synths (`acid`, `bass`, `reese`, `sub` presets) play the lowest note of a chord.

### 4.3 Library patterns (`lib`)

`{"lib": "kick.four_on_floor"}` uses a named pattern; other fields override it
(`{"lib": "bass.acid_1", "transpose": 2}`). Available:

| name | |
|------|--|
| `kick.four_on_floor`, `kick.four_with_ghost`, `kick.boom_bap`, `kick.trap`, `kick.dnb_two_step` (2 bars), `kick.breakbeat`, `kick.synthwave`, `kick.half_time` | kicks |
| `snare.backbeat`, `snare.half_time`, `snare.dnb` (2 bars), `snare.boom_bap`, `clap.house`, `snare.build_roll` (4 bars) | snares / claps |
| `hat.offbeat`, `hat.eighths`, `hat.sixteenths`, `hat.sixteenths_drive`, `hat.shuffle`, `hat.dnb`, `hat.trap_rolls` | hats |
| `perc.rim_syncopated`, `perc.shaker`, `perc.tresillo`, `perc.clave_son`, `perc.cowbell_offbeat`, `perc.ride` | percussion |
| `bass.offbeat`, `bass.rolling`, `bass.acid_1`, `bass.acid_2`, `bass.acid_3`, `bass.house`, `bass.minimal`, `bass.reese_long` (2 bars, grid 4), `bass.808_trap`, `bass.808_bounce`, `bass.synthwave_octaves` (grid 8) | bass lines (degrees) |
| `chords.minor_epic` (i VI III VII), `chords.minor_dark` (i iv VI v), `chords.pop` (I V vi IV), `chords.jazzy` (ii7 V7 Imaj7 vi7), `chords.stab_offbeat` | chords (grid 1 = one chord per bar, except the stab) |
| `arp.up`, `arp.updown`, `melody.pentatonic_hook`, `melody.bells_sparse` | melodic |

---

## 5. Pitch, key and octave

Degrees follow the song's `key` and `scale`, so changing `key`/`scale` re-harmonises every
degree-based pattern. The instrument decides the octave of degree `1` (the root in that octave,
`c` of the octave up to `b`): bass/acid/sub/reese = octave 1–2, pads and stabs = 3, leads, plucks,
arps and keys = 4, bells = 5, drums = 3. Override with the pattern's `octave` or the synth's
`octave`.

---

## 6. Instruments (`instrument.type`)

All parameters are optional; omitted ones use the defaults shown.

### Drums

| type    | parameters (default) |
|---------|----------------------|
| `kick`  | `tune` Hz (50), `pitch` env depth semitones (30), `pitch_decay` s (0.045), `decay` s (0.45), `click` 0..1 (0.5), `drive` 0..1 (0.2) |
| `snare` | `tune` Hz (185), `tone` body vs noise 0..1 (0.4), `decay` s (0.2), `snap` noise brightness 0..1 (0.6) |
| `clap`  | `tone` band-pass Hz (1200), `decay` s (0.25), `claps` bursts 1..6 (3), `spread` s between bursts (0.011) |
| `hat`   | `open` bool (false), `decay` s (0 = auto: 0.05 closed / 0.35 open), `tone` brightness 0..1 (0.6), `metal` metallic vs noise 0..1 (0.5) |
| `ride`  | `decay` (1.4), `tone` (0.5), `bell` (0.3) |
| `crash` | `decay` (1.8), `tone` (0.6) |
| `tom`   | `tune` Hz (110), `decay` (0.35), `pitch` drop semitones (7) |
| `perc`  | `kind`: `rim cowbell shaker clave conga snap` (rim), `pitch` semitones (0), `decay` multiplier (1) |

Kick, snare, clap, hat, tom and perc tracks are monophonic (a new hit chokes the previous one, so an
open hat is cut by the next hat on the same track – put open and closed hats on separate tracks if
you want them to overlap).

### Synth (`"type": "synth"`)

`preset` picks a base sound; every other field overrides it.

| preset     | sound | mono | default octave |
|------------|-------|------|----------------|
| `basic`    | saw through a low-pass | no | 4 |
| `acid`     | 303-style: ladder filter, high resonance, slide `^`, accent `!` | yes | 2 |
| `bass`     | punchy saw+square with sub | yes | 1 |
| `reese`    | detuned unison drum & bass bass | yes | 1 |
| `sub`      | 808 sine sub with drive and glide | yes | 1 |
| `pad`      | slow, wide detuned saw pad | no | 3 |
| `pluck`    | short plucked synth | no | 4 |
| `stab`     | short chord stab | no | 3 |
| `lead`     | lead with vibrato and glide | no | 4 |
| `arp`      | short pulse for arpeggios | no | 4 |
| `keys`     | FM electric piano | no | 4 |
| `bell`     | FM bell | no | 5 |
| `supersaw` | big 7-voice supersaw | no | 4 |

Patch fields: `osc`, `osc2` (`saw square pulse triangle sine noise fm`), `osc2_level` 0..1,
`osc2_detune` semitones (0.1 = slight detune, 12 = octave), `pw` pulse width, `unison` 1..7,
`detune` cents, `spread` stereo 0..1, `sub` 0..1, `noise` 0..1, `fm_ratio`, `fm_index`, `fm_decay`
s (for `osc: fm`), `filter` (`lowpass` 12 dB SVF, `ladder` 24 dB, `highpass`, `bandpass`),
`cutoff` 0..1, `resonance` 0..1, `env_amount` (filter envelope depth; 0.1 ≈ one octave),
`key_track` 0..1, amp envelope `attack decay sustain release` (seconds, sustain 0..1), filter
envelope `f_attack f_decay f_sustain f_release`, `glide` s, `mono` bool, `accent` 0..1, `drive`
0..1, `vibrato` semitones, `octave`, `level` dB.

**Cutoff scale** (also used by automation and filter effects): `0` = 20 Hz, `0.2` ≈ 80 Hz,
`0.3` ≈ 160 Hz, `0.4` ≈ 320 Hz, `0.5` ≈ 630 Hz, `0.6` ≈ 1.3 kHz, `0.7` ≈ 2.5 kHz,
`0.8` ≈ 5 kHz, `0.9` ≈ 10 kHz, `1` = 20 kHz.

### SFX (`"type": "sfx"`)

`kind`: `riser downlifter impact whoosh sub_drop reverse_cymbal`. Each hit plays the effect for
the hit's length – use holds: `steps="....x___" grid=1` is a 4-bar riser starting at bar 5 of an
8-bar build (it ends exactly at the drop).

---

## 7. Automation

```json
{"param": "cutoff", "section": "build", "points": [[0, 0.2], [8, 0.9]], "curve": "exp"}
{"param": "cutoff", "section": "build", "points": [[0, 0.2], [1, 0.9]], "relative": true}
{"param": "volume", "lfo": {"period": 0.25, "min": 0.4, "max": 1, "shape": "sine"}}
```

- `param`: `cutoff` (0..1), `resonance` (0..1), `volume` (multiplier 0..1, 1 = unchanged), `pan`
  (-1..1), `reverb`, `delay` (send 0..1), `drive` (0..1).
- `points`: `[bar, value]` pairs. With `section`, bars count from the start of every instance of that
  section (matched like `play` keys) and the lane only acts there; without, bars are absolute song
  bars. `relative: true` makes positions fractions 0..1 of the section (robust to length fitting).
- `curve`: `linear exp log smooth step`. Before the first / after the last point the value holds.
- `lfo`: `period` in bars (0.25 = a beat), `min`, `max`, `shape` `sine triangle saw square`.
- Several lanes for the same parameter: the last active lane wins.
- On synth tracks `cutoff`/`resonance` drive the synth filter; on drum tracks they drive a track
  low-pass (open = 1).

Text form: `auto cutoff section=build curve=exp points=0:0.2,8:0.9` ·
`auto volume lfo=0.25:0.4:1:sine`.

---

## 8. Effects, sends, sidechain, master

Insert effects (`fx`, text: `fx drive amount=0.4`):

| type         | fields (default) |
|--------------|------------------|
| `drive`      | `amount` 0..1, `mix` (1) |
| `crush`      | `bits` 2..16 (8), `rate` sample-hold 1..32 (1), `mix` (1) |
| `chorus`     | `rate` Hz (0.8), `depth` (0.5), `mix` (0.5) |
| `delay`      | `time` note value (`3/16`), `feedback` (0.35), `mix` (0.25) |
| `reverb`     | `size` (0.5), `damp` (0.5), `mix` (0.25) |
| `lowpass`    | `cutoff` 0..1, `resonance` (0) |
| `highpass`   | `cutoff` 0..1, `resonance` (0) |
| `compressor` | `threshold` dBFS (-18), `ratio` (3) |

Note values: `1/4`, `1/8`, `3/16`, `1/16`, dotted `1/8d`, triplet `1/8t`.

Sends: every track has `reverb` and `delay` sends into one shared reverb and one shared ping-pong
delay (cheaper and more coherent than many inserts). `sidechain` ducks the track on every kick hit
(4 ms attack, release `master.pump_release` beats) – use 0.4–0.9 on bass and pads for the classic
pump.

`master` (all optional): `lufs` target loudness (-14), `ceiling` peak dBFS (-1), `glue`
compression 0..1 (0.4), `reverb_size` (0.7), `reverb_damp` (0.5), `delay_time` (`3/16`),
`delay_feedback` (0.35), `pump_release` (0.6).

The master bus removes rumble, normalises to the target loudness, glues and limits with
look-ahead, so the output never exceeds the ceiling. Relative track `gain` is what matters.

---

## 9. Text form

One item per line; `#` starts a comment line; indentation is optional. `key=value` pairs map to the
JSON fields of the item; quote values containing spaces (`steps="x... x..."`).

```text
song bpm=… key=… scale=… swing=… seed=… title="…"
section [name] kind bars
arrange name name name …
master lufs=-14 ceiling=-1 glue=0.4 …
track NAME TYPE instrument-params… gain= pan= mute= reverb= delay= sidechain=
  pattern NAME steps="…" | notes="…" | lib=… [grid= gate= vel= octave= transpose= prob= humanize= note=]
  play key=pattern key=a,b,c key=-
  auto PARAM [section=… curve=… relative=true] points=bar:value,… | lfo=period:min:max[:shape]
  fx TYPE field=value …
```

`pattern`, `play`, `auto` and `fx` apply to the most recent `track`.

---

## 10. Presets

| id | style | bpm | key |
|----|-------|-----|-----|
| `techno_driving` | peak-time techno, rolling bass, acid line, pump | 132 | A minor |
| `techno_dark` | warehouse techno, rumble, metallic percussion | 128 | F phrygian |
| `techno_minimal` | minimal techno, rims, sparse bass, delayed blips | 124 | D minor |
| `house` | deep/classic house, minor-7th chord stabs | 124 | C minor |
| `lofi_chill` | lo-fi hip-hop for tutorials, swung drums, jazzy keys, vinyl | 80 | F major |
| `ambient_cinematic` | pads, bells, impacts, risers | 70 | D minor |
| `dnb` | drum & bass, reese bass, pads | 174 | E minor |
| `trap` | half-time trap, 808 slides, hat rolls | 140 | C harmonic minor |
| `pop_corporate` | bright pop, plucks, piano, I–V–vi–IV | 112 | G major |
| `synthwave` | 80s, gated snare, octave bass, arps | 100 | A minor |

Parameters (all optional): `bpm`, `key`, `scale`, `seconds` (fit length, see §11), `intensity`
0..1 (0 = sparse/soft: optional layers removed, less pump and glue; 1 = full and pumping; default
0.6), `variation` (0 = canonical; other numbers pick different bass lines, chord progressions,
melodies and tunings – "variation 3 of techno_driving" is reproducible).

---

## 11. Rendering API (Rust)

```rust
use fanout_synth::{presets, render, render_with, fit_length, render_sfx, BitDepth, PresetParams,
                   RenderOptions, SfxKind, SfxMarker, Song};

let song = presets::instantiate("lofi_chill", &PresetParams { seconds: Some(45.0), ..Default::default() })?;
let song = Song::parse(text_or_json)?;                       // JSON or text form, validated
let song = fit_length(&song, 30.0)?;                          // exactly 30 s, ends with the outro
let out = render_with(&song, &RenderOptions { stems: true, tail_ms: 0.0, master: true },
                      &mut |progress| true /* return false to cancel */)?;
out.mix.write_wav("music.wav", BitDepth::Pcm24)?;            // or .to_wav(BitDepth::Pcm16) bytes
out.grid.beats_ms; out.grid.bars_ms; out.grid.sections;       // beat-synced cutting
out.stems;                                                    // one per track + "fx_returns"
let sfx = render_sfx(&[SfxMarker { at_ms: 4200.0, kind: SfxKind::Whoosh, length_ms: None, gain_db: 0.0 }],
                     Some(30_000.0), 1);                      // SFX stem aligned to cut times
```

- Output: 48 kHz, stereo, f32 internally; WAV 16-bit (dithered), 24-bit or 32-bit float.
- **Length fitting** picks the bar count nearest to the requested time at the current tempo,
  grows/shrinks the main sections (intro and outro are kept, an outro is appended if the song has
  one), renames resized sections `drop_2` etc. (they still match `play`/automation keys for `drop`),
  then nudges the tempo so the last bar ends exactly at the requested second.
- The render length is exactly the arrangement (`tail_ms` adds ring-out time); the last 30 ms are
  faded so nothing clicks.
- **Beat grid**: `bpm`, `beat_ms`, `bar_ms`, `beats_ms` (every beat), `bars_ms` (every downbeat),
  `sections` (`name`, `kind`, `start_bar`, `bars`, `start_ms`, `end_ms`), `duration_ms`.
- **SFX markers**: `riser` and `reverse_cymbal` *end* at `at_ms` (they build up to the cut),
  `whoosh` is centred on it, `impact`, `downlifter` and `sub_drop` *start* at it. Default lengths:
  riser 4 s, downlifter 2.5 s, impact 2.5 s, whoosh 0.9 s, sub drop 1.8 s, reverse cymbal 2 s.
- Other entry points: `presets::list()`, `presets::library::list()`, `Song::to_text()`,
  `Song::to_json()`, `fanout_synth::DOCS` (this document), `song_schema()` (feature `schema`).

---

## 12. Tips for a good mix

- Keep the kick around `gain` -3, bass -1 … -5, claps/snares -4 … -8, hats -9 … -15, pads -6 …
  -10, leads/arps -8 … -12, SFX -10 … -15. Everything else is handled by the master.
- Put `sidechain` 0.5–0.9 on bass and pads in dance music; leave it off in lo-fi / ambient.
- Use `reverb` sends (0.2–0.6) on claps, pads, bells and plucks, not on kick and bass.
- Bass lines sound best in octaves 1–2, chords in 3–4, melodies in 4–5.
- Build tension with an `exp` cutoff ramp and a riser in `build` sections, then hit the `drop` with a
  crash (`once` pattern `steps="x..............." grid=1`) and an impact.
- Use `<a b>` alternation and `?` probabilities for variation without writing long patterns;
  `humanize` 0.2–0.5 on hats and percussion for groove.
- Changing `seed` re-rolls probabilities and humanize; everything else stays the same.
