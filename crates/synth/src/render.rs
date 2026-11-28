//! The offline renderer: song → 48 kHz stereo PCM (+ stems, beat grid), master bus and WAV export.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::dsp::dynamics::{self, Compressor};
use crate::dsp::filter::Svf;
use crate::dsp::fx::{Chorus, Crusher, PingPong, Reverb, parse_note_value};
use crate::dsp::{SAMPLE_RATE, SR, cutoff_hz, db_to_gain, gain_to_db, pan_gains, saturate};
use crate::error::{Error, Result};
use crate::instrument::synth::Patch;
use crate::instrument::{Instrument, Mods, NoteOn, Voice};
use crate::rng::{hash, hash_str};
use crate::sequence::{self, BeatGrid, Event, Lane, PitchContext, param_at};
use crate::song::{Effect, Param, Song};

/// Interleaved stereo 32-bit float PCM at [`SAMPLE_RATE`].
#[derive(Debug, Clone, PartialEq)]
pub struct Pcm {
    pub sample_rate: u32,
    /// Interleaved L/R samples.
    pub samples: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BitDepth {
    Pcm16,
    #[default]
    Pcm24,
    Float32,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    pub fn duration_ms(&self) -> f64 {
        self.frames() as f64 * 1000.0 / self.sample_rate as f64
    }

    pub fn peak_db(&self) -> f32 {
        gain_to_db(dynamics::peak(&self.samples))
    }

    pub fn loudness_lufs(&self) -> f32 {
        dynamics::loudness_lufs(&self.samples)
    }

    /// Encode as a RIFF/WAVE file. 16-bit output uses deterministic TPDF dither.
    pub fn to_wav(&self, depth: BitDepth) -> Vec<u8> {
        let (bits, fmt): (u16, u16) = match depth {
            BitDepth::Pcm16 => (16, 1),
            BitDepth::Pcm24 => (24, 1),
            BitDepth::Float32 => (32, 3),
        };
        let channels = 2u16;
        let block = channels * bits / 8;
        let data_len = self.frames() as u32 * block as u32;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&fmt.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        out.extend_from_slice(&(self.sample_rate * block as u32).to_le_bytes());
        out.extend_from_slice(&block.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        let mut dither = crate::rng::Noise::new(0xD17E);
        for &s in &self.samples {
            let s = if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            match depth {
                BitDepth::Pcm16 => {
                    let d = (dither.tick() + dither.tick()) * 0.5;
                    let v = (s * 32767.0 + d).round().clamp(-32768.0, 32767.0) as i16;
                    out.extend_from_slice(&v.to_le_bytes());
                }
                BitDepth::Pcm24 => {
                    let v = (s as f64 * 8_388_607.0)
                        .round()
                        .clamp(-8_388_608.0, 8_388_607.0) as i32;
                    out.extend_from_slice(&v.to_le_bytes()[..3]);
                }
                BitDepth::Float32 => out.extend_from_slice(&s.to_le_bytes()),
            }
        }
        out
    }

    pub fn write_wav(&self, path: impl AsRef<Path>, depth: BitDepth) -> Result<()> {
        if let Some(dir) = path.as_ref().parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_wav(depth))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct RenderOptions {
    /// Also render one stem per track (plus an `fx_returns` stem with reverb/delay).
    pub stems: bool,
    /// Extra time after the last bar so tails can ring out (then faded). 0 = end exactly on the bar.
    pub tail_ms: f64,
    /// Apply loudness normalisation + glue + limiter (default true).
    pub master: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            stems: false,
            tail_ms: 0.0,
            master: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Stem {
    pub name: String,
    pub pcm: Pcm,
}

#[derive(Debug, Clone)]
pub struct Rendered {
    pub mix: Pcm,
    pub stems: Vec<Stem>,
    pub grid: BeatGrid,
    /// Integrated loudness of the mix.
    pub lufs: f32,
    pub peak_db: f32,
}

/// Render with default options.
pub fn render(song: &Song) -> Result<Rendered> {
    render_with(song, &RenderOptions::default(), &mut |_| true)
}

enum FxState {
    Drive { amount: f32, mix: f32 },
    Crush(Crusher, f32),
    Chorus(Chorus),
    Delay(PingPong, f32),
    Reverb(Reverb, f32),
    Lowpass([Svf; 2]),
    Highpass([Svf; 2]),
    Comp(Compressor),
}

impl FxState {
    fn new(e: &Effect, beat_secs: f32) -> Result<FxState> {
        Ok(match e {
            Effect::Drive { amount, mix } => FxState::Drive {
                amount: amount.clamp(0.0, 1.0),
                mix: mix.clamp(0.0, 1.0),
            },
            Effect::Crush { bits, rate, mix } => {
                FxState::Crush(Crusher::new(*bits, *rate), mix.clamp(0.0, 1.0))
            }
            Effect::Chorus { rate, depth, mix } => {
                FxState::Chorus(Chorus::new(*rate, *depth, *mix))
            }
            Effect::Delay {
                time,
                feedback,
                mix,
            } => FxState::Delay(
                PingPong::new(parse_note_value(time)? * beat_secs, *feedback),
                mix.clamp(0.0, 1.0),
            ),
            Effect::Reverb { size, damp, mix } => {
                FxState::Reverb(Reverb::new(*size, *damp), mix.clamp(0.0, 1.0))
            }
            Effect::Lowpass { cutoff, resonance } => {
                let f = Svf::new(cutoff_hz(*cutoff), *resonance);
                FxState::Lowpass([f.clone(), f])
            }
            Effect::Highpass { cutoff, resonance } => {
                let f = Svf::new(cutoff_hz(*cutoff), *resonance);
                FxState::Highpass([f.clone(), f])
            }
            Effect::Compressor { threshold, ratio } => {
                FxState::Comp(Compressor::new(*threshold, *ratio, 0.005, 0.12, 0.0))
            }
        })
    }

    #[inline]
    fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        match self {
            FxState::Drive { amount, mix } => {
                let wl = saturate(l, *amount);
                let wr = saturate(r, *amount);
                (l + (wl - l) * *mix, r + (wr - r) * *mix)
            }
            FxState::Crush(c, mix) => {
                let (wl, wr) = c.process(l, r);
                (l + (wl - l) * *mix, r + (wr - r) * *mix)
            }
            FxState::Chorus(c) => c.process(l, r),
            FxState::Delay(d, mix) => {
                let (wl, wr) = d.process(l, r);
                (l + wl * *mix, r + wr * *mix)
            }
            FxState::Reverb(v, mix) => {
                let (wl, wr) = v.process(l, r);
                (
                    l * (1.0 - *mix * 0.5) + wl * *mix * REVERB_GAIN,
                    r * (1.0 - *mix * 0.5) + wr * *mix * REVERB_GAIN,
                )
            }
            FxState::Lowpass(f) => (f[0].lp(l), f[1].lp(r)),
            FxState::Highpass(f) => (f[0].hp(l), f[1].hp(r)),
            FxState::Comp(c) => c.process(l, r),
        }
    }
}

/// Wet gain of the Freeverb network (keeps its output roughly at input loudness).
const REVERB_GAIN: f32 = 1.0;
const BLOCK: usize = 128;
const MAX_POLY: usize = 24;

struct TrackRt {
    inst: Instrument,
    patch: Option<Patch>,
    mono_synth: bool,
    choke_group: bool,
    events: Vec<Event>,
    next: usize,
    prev_slide: bool,
    voices: Vec<Voice>,
    lanes: Vec<Lane>,
    fx: Vec<FxState>,
    filt: [Svf; 2],
    filt_auto: bool,
    gain: f32,
    pan: f32,
    reverb: f32,
    delay: f32,
    sidechain: f32,
    seed: u64,
    counter: u64,
    // Per-block parameter values (previous, current) for smooth interpolation.
    vol: (f32, f32),
    pan_l: (f32, f32),
    pan_r: (f32, f32),
    rev_v: (f32, f32),
    del_v: (f32, f32),
    drive_v: (f32, f32),
    started: bool,
    max_poly: usize,
    stem: Option<Vec<f32>>,
}

impl TrackRt {
    fn trigger(&mut self, ev: &Event) {
        self.counter += 1;
        let on = NoteOn {
            note: ev.note,
            vel: ev.vel,
            accent: ev.accent,
            gate: ev.len.min(u32::MAX as u64) as u32,
            seed: hash(self.seed, &[self.counter]),
        };
        if self.mono_synth {
            let prev_slide = std::mem::replace(&mut self.prev_slide, ev.slide);
            if let Some(Voice::Synth(v)) = self.voices.iter_mut().rev().find(|v| !v.done()) {
                if prev_slide && v.gate_open() {
                    v.slide_to(&on);
                } else {
                    v.retrigger(&on);
                }
                return;
            }
        } else if self.choke_group {
            for v in &mut self.voices {
                v.choke();
            }
        } else {
            // Choke the oldest voices beyond the polyphony limit.
            let live = self.voices.iter().filter(|v| !v.is_choking()).count();
            let excess = (live + 1).saturating_sub(self.max_poly);
            for v in self
                .voices
                .iter_mut()
                .filter(|v| !v.is_choking())
                .take(excess)
            {
                v.choke();
            }
        }
        self.voices
            .push(Voice::new(&self.inst, self.patch.as_ref(), &on));
    }
}

/// Frames rendered per parallel chunk (~1.4 s).
const CHUNK: usize = BLOCK * 512;

struct ChunkOut {
    dry: Vec<f32>,
    rev: Vec<f32>,
    del: Vec<f32>,
    active: bool,
}

impl ChunkOut {
    fn new() -> Self {
        Self {
            dry: vec![0.0; CHUNK * 2],
            rev: vec![0.0; CHUNK * 2],
            del: vec![0.0; CHUNK * 2],
            active: false,
        }
    }
}

#[derive(Clone, Copy)]
struct FrameInfo {
    samples_per_bar: f64,
    song_frames: usize,
}

impl TrackRt {
    /// Nothing sounds and nothing starts in this chunk (and no effect tails to run).
    fn idle(&self, start: usize, n: usize) -> bool {
        self.voices.is_empty()
            && self.fx.is_empty()
            && self
                .events
                .get(self.next)
                .is_none_or(|e| e.start as usize >= start + n)
    }

    /// Keep block-rate parameter state in sync while skipping an idle chunk.
    fn skip_chunk(&mut self, start: usize, n: usize, f: &FrameInfo) {
        let last_block = start + n.saturating_sub(1) / BLOCK * BLOCK;
        self.update_params(last_block as f64 / f.samples_per_bar);
        self.update_params(last_block as f64 / f.samples_per_bar);
    }

    fn update_params(&mut self, bar: f64) -> Mods {
        let first = !self.started;
        self.started = true;
        let upd = |pair: &mut (f32, f32), v: f32| {
            pair.0 = if first { v } else { pair.1 };
            pair.1 = v;
        };
        upd(
            &mut self.vol,
            lane_or(&self.lanes, Param::Volume, bar, 1.0).clamp(0.0, 2.0),
        );
        let pan = lane_or(&self.lanes, Param::Pan, bar, self.pan).clamp(-1.0, 1.0);
        let (gl, gr) = pan_gains(pan);
        upd(&mut self.pan_l, gl);
        upd(&mut self.pan_r, gr);
        upd(
            &mut self.rev_v,
            lane_or(&self.lanes, Param::Reverb, bar, self.reverb).clamp(0.0, 1.0),
        );
        upd(
            &mut self.del_v,
            lane_or(&self.lanes, Param::Delay, bar, self.delay).clamp(0.0, 1.0),
        );
        upd(
            &mut self.drive_v,
            lane_or(&self.lanes, Param::Drive, bar, 0.0).clamp(0.0, 1.0),
        );
        let mods = Mods {
            cutoff: param_at(&self.lanes, Param::Cutoff, bar),
            resonance: param_at(&self.lanes, Param::Resonance, bar),
        };
        if self.filt_auto {
            let hz = cutoff_hz(mods.cutoff.unwrap_or(1.0));
            let res = mods.resonance.unwrap_or(0.0);
            self.filt[0].set(hz, res);
            self.filt[1].set(hz, res);
        }
        mods
    }

    fn render_chunk(
        &mut self,
        start: usize,
        n: usize,
        duck: &[f32],
        out: &mut ChunkOut,
        f: &FrameInfo,
    ) {
        let mut b0 = 0;
        while b0 < n {
            let bn = BLOCK.min(n - b0);
            let bstart = start + b0;
            let mods = self.update_params(bstart as f64 / f.samples_per_bar);
            for i in 0..bn {
                let abs = (bstart + i) as u64;
                while self.next < self.events.len() && self.events[self.next].start <= abs {
                    let ev = self.events[self.next].clone();
                    self.next += 1;
                    if (ev.start as usize) < f.song_frames {
                        self.trigger(&ev);
                    }
                }
                let mut l = 0.0;
                let mut r = 0.0;
                for v in self.voices.iter_mut() {
                    let (a, c) = v.next(&mods);
                    l += a;
                    r += c;
                }
                if self.filt_auto {
                    l = self.filt[0].lp(l);
                    r = self.filt[1].lp(r);
                }
                for fx in self.fx.iter_mut() {
                    (l, r) = fx.process(l, r);
                }
                let x = i as f32 / bn as f32;
                let lerp = |p: (f32, f32)| p.0 + (p.1 - p.0) * x;
                let drive = lerp(self.drive_v);
                if drive > 0.0 {
                    l = saturate(l, drive);
                    r = saturate(r, drive);
                }
                let g = self.gain * lerp(self.vol) * (1.0 - self.sidechain * duck[b0 + i] * 0.9);
                let ol = crate::dsp::flush(l * g * lerp(self.pan_l));
                let or = crate::dsp::flush(r * g * lerp(self.pan_r));
                let k = (b0 + i) * 2;
                out.dry[k] = ol;
                out.dry[k + 1] = or;
                let rv = lerp(self.rev_v);
                let dv = lerp(self.del_v);
                out.rev[k] = ol * rv;
                out.rev[k + 1] = or * rv;
                out.del[k] = ol * dv;
                out.del[k + 1] = or * dv;
            }
            self.voices.retain(|v| !v.done());
            b0 += bn;
        }
    }
}

fn lane_or(lanes: &[Lane], p: Param, bar: f64, default: f32) -> f32 {
    param_at(lanes, p, bar).unwrap_or(default)
}

/// Kick ducking envelope generator ("pump").
struct Pump {
    hits: Vec<u64>,
    next: usize,
    last_hit: Option<u64>,
    start_level: f32,
    level: f32,
    attack: f32,
    release: f32,
}

impl Pump {
    #[inline]
    fn next(&mut self, abs: u64) -> f32 {
        while self.next < self.hits.len() && self.hits[self.next] <= abs {
            self.last_hit = Some(self.hits[self.next]);
            self.start_level = self.level;
            self.next += 1;
        }
        if let Some(h) = self.last_hit {
            let dt = (abs - h) as f32;
            self.level = if dt < self.attack {
                self.start_level + (1.0 - self.start_level) * dt / self.attack
            } else {
                let x = (dt - self.attack) / self.release;
                if x >= 1.0 {
                    0.0
                } else {
                    1.0 - x * x * (3.0 - 2.0 * x)
                }
            };
        }
        self.level
    }
}

/// Render a song. `progress` receives 0..1 and may return `false` to cancel.
pub fn render_with(
    song: &Song,
    opts: &RenderOptions,
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<Rendered> {
    song.validate()?;
    let timeline = song.timeline()?;
    let ctx = PitchContext::new(song)?;
    let grid = sequence::beat_grid(song, &timeline);
    let spb = song.seconds_per_bar();
    let beat_secs = (spb / 4.0) as f32;
    let song_frames = (grid.duration_ms / 1000.0 * SR as f64).round() as usize;
    let tail_frames = (opts.tail_ms.max(0.0) / 1000.0 * SR as f64).round() as usize;
    let frames = song_frames + tail_frames;

    let mut tracks = Vec::new();
    let mut kick_hits = Vec::new();
    for t in song.tracks.iter().filter(|t| !t.mute) {
        let events = sequence::compile_track(song, t, &timeline, &ctx)?;
        if t.instrument.is_kick() {
            kick_hits.extend(events.iter().map(|e| e.start));
        }
        let patch = match &t.instrument {
            Instrument::Synth(p) => Some(p.resolve()),
            _ => None,
        };
        let lanes: Vec<Lane> = t
            .automation
            .iter()
            .map(|a| Lane::new(a, &timeline))
            .collect();
        let is_synth = matches!(t.instrument, Instrument::Synth(_));
        let filt_auto = !is_synth
            && lanes
                .iter()
                .any(|l| matches!(l.param, Param::Cutoff | Param::Resonance));
        let fx =
            t.fx.iter()
                .map(|e| FxState::new(e, beat_secs))
                .collect::<Result<Vec<_>>>()?;
        tracks.push(TrackRt {
            mono_synth: patch.as_ref().is_some_and(|p| p.mono),
            choke_group: matches!(
                t.instrument,
                Instrument::Kick(_)
                    | Instrument::Snare(_)
                    | Instrument::Clap(_)
                    | Instrument::Hat(_)
                    | Instrument::Tom(_)
                    | Instrument::Perc(_)
            ),
            inst: t.instrument.clone(),
            patch,
            events,
            next: 0,
            prev_slide: false,
            voices: Vec::new(),
            lanes,
            fx,
            filt: [Svf::default(), Svf::default()],
            filt_auto,
            gain: db_to_gain(t.gain),
            pan: t.pan.clamp(-1.0, 1.0),
            reverb: t.reverb.clamp(0.0, 1.0),
            delay: t.delay.clamp(0.0, 1.0),
            sidechain: t.sidechain.clamp(0.0, 1.0),
            seed: hash(song.seed, &[hash_str(&t.name)]),
            counter: 0,
            vol: (1.0, 1.0),
            pan_l: (1.0, 1.0),
            pan_r: (1.0, 1.0),
            rev_v: (0.0, 0.0),
            del_v: (0.0, 0.0),
            drive_v: (0.0, 0.0),
            started: false,
            max_poly: match t.instrument {
                Instrument::Ride(_) | Instrument::Crash(_) => 3,
                Instrument::Sfx(_) => 4,
                _ => MAX_POLY,
            },
            stem: if opts.stems {
                Some(vec![0.0; frames * 2])
            } else {
                None
            },
        });
    }
    kick_hits.sort_unstable();
    kick_hits.dedup();
    let mut pump = Pump {
        hits: kick_hits,
        next: 0,
        last_hit: None,
        start_level: 0.0,
        level: 0.0,
        attack: SR * 0.004,
        release: (song.master.pump_release.clamp(0.1, 2.0) * beat_secs * SR).max(64.0),
    };

    let mut mix = vec![0.0f32; frames * 2];
    let mut returns = if opts.stems {
        Some(vec![0.0f32; frames * 2])
    } else {
        None
    };
    let mut duck = vec![0.0f32; CHUNK];
    let mut verb = Reverb::new(song.master.reverb_size, song.master.reverb_damp);
    let mut delay = PingPong::new(
        parse_note_value(&song.master.delay_time)? * beat_secs,
        song.master.delay_feedback,
    );
    let frame = FrameInfo {
        samples_per_bar: spb * SR as f64,
        song_frames,
    };
    let mut outs: Vec<ChunkOut> = tracks.iter().map(|_| ChunkOut::new()).collect();
    let mut send_rev = vec![0.0f32; CHUNK * 2];
    let mut send_del = vec![0.0f32; CHUNK * 2];
    let chunks = frames.div_ceil(CHUNK);

    for c in 0..chunks {
        let start = c * CHUNK;
        let n = CHUNK.min(frames - start);
        for (i, d) in duck.iter_mut().take(n).enumerate() {
            *d = pump.next((start + i) as u64);
        }
        // Tracks are independent within a chunk: render them in parallel, then sum in a fixed order
        // (deterministic regardless of thread scheduling).
        let duck_ref = &duck[..n];
        std::thread::scope(|s| {
            for (t, o) in tracks.iter_mut().zip(outs.iter_mut()) {
                if t.idle(start, n) {
                    t.skip_chunk(start, n, &frame);
                    o.active = false;
                    continue;
                }
                o.active = true;
                s.spawn(move || t.render_chunk(start, n, duck_ref, o, &frame));
            }
        });
        send_rev[..n * 2].fill(0.0);
        send_del[..n * 2].fill(0.0);
        for (t, o) in tracks.iter_mut().zip(outs.iter()) {
            if !o.active {
                continue;
            }
            let dst = &mut mix[start * 2..(start + n) * 2];
            for (d, s) in dst.iter_mut().zip(&o.dry[..n * 2]) {
                *d += s;
            }
            if let Some(st) = t.stem.as_mut() {
                st[start * 2..(start + n) * 2].copy_from_slice(&o.dry[..n * 2]);
            }
            for (d, s) in send_rev[..n * 2].iter_mut().zip(&o.rev[..n * 2]) {
                *d += s;
            }
            for (d, s) in send_del[..n * 2].iter_mut().zip(&o.del[..n * 2]) {
                *d += s;
            }
        }
        for i in 0..n {
            let (dl, dr) = delay.process(send_del[i * 2], send_del[i * 2 + 1]);
            // Delay echoes get a little of the reverb too.
            let (wl, wr) = verb.process(send_rev[i * 2] + dl * 0.3, send_rev[i * 2 + 1] + dr * 0.3);
            let ol = dl + wl * REVERB_GAIN;
            let or = dr + wr * REVERB_GAIN;
            let k = (start + i) * 2;
            mix[k] += ol;
            mix[k + 1] += or;
            if let Some(s) = returns.as_mut() {
                s[k] += ol;
                s[k + 1] += or;
            }
        }
        if !progress(0.9 * (c + 1) as f32 / chunks as f32) {
            return Err(Error::Cancelled);
        }
    }

    if mix.iter().any(|x| !x.is_finite()) {
        return Err(Error::Invalid("render produced non-finite samples".into()));
    }

    let ceiling = db_to_gain(song.master.ceiling.clamp(-20.0, 0.0));
    let stem_gain = if opts.master {
        master_bus(&mut mix, song, ceiling)
    } else {
        1.0
    };
    end_fade(&mut mix, song_frames, tail_frames);

    let mut stems = Vec::new();
    if opts.stems {
        let mut list: Vec<(String, Vec<f32>)> = tracks
            .iter_mut()
            .zip(song.tracks.iter().filter(|t| !t.mute))
            .map(|(rt, t)| (t.name.clone(), rt.stem.take().unwrap_or_default()))
            .collect();
        list.push(("fx_returns".into(), returns.take().unwrap_or_default()));
        for (name, mut s) in list {
            for x in s.iter_mut() {
                *x *= stem_gain;
            }
            dynamics::limit(&mut s, ceiling);
            end_fade(&mut s, song_frames, tail_frames);
            stems.push(Stem {
                name,
                pcm: Pcm {
                    sample_rate: SAMPLE_RATE,
                    samples: s,
                },
            });
        }
    }
    let lufs = dynamics::loudness_lufs(&mix);
    let peak_db = gain_to_db(dynamics::peak(&mix));
    progress(1.0);
    Ok(Rendered {
        mix: Pcm {
            sample_rate: SAMPLE_RATE,
            samples: mix,
        },
        stems,
        grid,
        lufs,
        peak_db,
    })
}

/// Master chain: rumble high-pass, loudness normalisation, glue compression, limiter.
/// Returns the static gain applied (for stems).
fn master_bus(mix: &mut [f32], song: &Song, ceiling: f32) -> f32 {
    let target = song.master.lufs.clamp(-40.0, -6.0);
    let mut hp = [Svf::default(), Svf::default()];
    for f in hp.iter_mut() {
        f.set_q(22.0, 0.707);
    }
    for fr in mix.as_chunks_mut::<2>().0.iter_mut() {
        fr[0] = hp[0].hp(fr[0]);
        fr[1] = hp[1].hp(fr[1]);
    }
    let l0 = dynamics::loudness_lufs(mix);
    if l0 <= -69.0 {
        return 1.0;
    }
    let apply = |mix: &mut [f32], g: f32| mix.iter_mut().for_each(|x| *x *= g);
    let g1 = db_to_gain((target - l0).clamp(-40.0, 40.0));
    apply(mix, g1);
    let glue = song.master.glue.clamp(0.0, 1.0);
    if glue > 0.0 {
        let mut c = Compressor::new(target + 5.0, 1.0 + 3.0 * glue, 0.012, 0.18, 0.0);
        for fr in mix.as_chunks_mut::<2>().0.iter_mut() {
            let (l, r) = c.process(fr[0], fr[1]);
            fr[0] = l;
            fr[1] = r;
        }
    }
    let l1 = dynamics::loudness_lufs(mix);
    let g2 = db_to_gain((target - l1).clamp(-20.0, 20.0));
    apply(mix, g2);
    dynamics::limit(mix, ceiling);
    let mut total = g1 * g2;
    let l2 = dynamics::loudness_lufs(mix);
    if l2 < target - 0.5 {
        let g3 = db_to_gain((target - l2).min(4.0));
        apply(mix, g3);
        dynamics::limit(mix, ceiling);
        total *= g3;
    }
    total
}

/// Fade out the end so nothing is cut with a click (30 ms on the bar, or the second half of the tail).
fn end_fade(buf: &mut [f32], song_frames: usize, tail_frames: usize) {
    let frames = buf.len() / 2;
    let fade = if tail_frames > 0 {
        (tail_frames / 2).max(480)
    } else {
        (SR * 0.03) as usize
    }
    .min(frames);
    let _ = song_frames;
    for i in 0..fade {
        let idx = frames - fade + i;
        let g = 1.0 - (i + 1) as f32 / fade as f32;
        let g = g * g;
        buf[idx * 2] *= g;
        buf[idx * 2 + 1] *= g;
    }
}
