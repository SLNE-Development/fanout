/**
 * Pure functions (no React, no Tauri) for beat-synced editing, shared by the editor panels "Schnitt im Takt"
 * and "Soundeffekte" and by the "Aus Clips erstellen" pipeline (makeVideo.ts). The CLI/MCP mirror the same
 * steps, see docs/roadmap/make-video.md.
 *
 * Times: music grids are in ms from the start of the music file; `offsetMs` places it on the timeline
 * (track `start_ms - in_ms`). Clip `in_ms`/`out_ms` are source times, cut times are timeline times.
 */
import type { Clip, MarkerKind, Overlay, Project } from '../../../../lib/project';
import type { SfxKind, SfxMarker } from '../../../../lib/synth';

export type SectionLike = { kind: string; start_ms: number; end_ms: number };

/** A beat grid placed on the timeline. */
export type TimelineGrid = {
  /** Every beat (incl. downbeats), ascending timeline ms. */
  beats: number[];
  /** Every downbeat (bar start), ascending timeline ms. */
  bars: number[];
  /** Song sections (generated music only), timeline ms. */
  sections: SectionLike[];
};

/** Puts a music grid (file times) on the timeline and keeps only the part the track plays. */
export function placeGrid(
  grid: { beats_ms: number[]; bars_ms?: number[]; downbeats_ms?: number[]; sections?: SectionLike[] },
  track: { start_ms: number; in_ms?: number; out_ms: number },
): TimelineGrid {
  const inMs = track.in_ms ?? 0;
  const offset = track.start_ms - inMs;
  const keep = (ms: number) => ms >= inMs - 1 && ms <= track.out_ms + 1;
  const map = (list: number[]) => list.filter(keep).map((ms) => Math.round(ms + offset));
  return {
    beats: map(grid.beats_ms),
    bars: map(grid.bars_ms ?? grid.downbeats_ms ?? []),
    sections: (grid.sections ?? [])
      .map((s) => ({ kind: s.kind, start_ms: Math.max(track.start_ms, s.start_ms + offset), end_ms: Math.min(track.start_ms + track.out_ms - inMs, s.end_ms + offset) }))
      .filter((s) => s.end_ms > s.start_ms),
  };
}

/** How often to cut. `energy` follows the music: every 2 beats in drops/choruses, every bar elsewhere. */
export type CutUnit = 'beat' | 'two_beats' | 'bar' | 'energy';

const HIGH_ENERGY = new Set(['drop', 'chorus']);
const MID_ENERGY = new Set(['build', 'main', 'verse', 'bridge']);

/** Energy weight of a music section kind (0..1). */
export function sectionEnergy(kind: string | undefined): number {
  if (!kind) return 0.5;
  const base = kind.replace(/_\d+$/, '');
  if (HIGH_ENERGY.has(base)) return 1;
  if (MID_ENERGY.has(base)) return 0.6;
  return 0.25; // intro, outro, break
}

export function sectionAt(grid: TimelineGrid, t: number): SectionLike | undefined {
  return grid.sections.find((s) => t >= s.start_ms && t < s.end_ms);
}

/** Candidate cut times for a unit (ascending, unique). */
export function cutGrid(grid: TimelineGrid, unit: CutUnit): number[] {
  const bars = grid.bars.length ? grid.bars : grid.beats.filter((_, i) => i % 4 === 0);
  const firstBar = bars[0];
  const phase = firstBar === undefined ? 0 : Math.max(0, grid.beats.findIndex((b) => Math.abs(b - firstBar) < 2));
  const even = grid.beats.filter((_, i) => (((i - phase) % 2) + 2) % 2 === 0);
  let points: number[];
  switch (unit) {
    case 'beat':
      points = grid.beats;
      break;
    case 'two_beats':
      points = even;
      break;
    case 'bar':
      points = bars;
      break;
    case 'energy':
      points = grid.sections.length
        ? [...bars, ...even.filter((b) => sectionEnergy(sectionAt(grid, b)?.kind) >= 1)]
        : bars;
      break;
  }
  return [...new Set(points.map((p) => Math.round(p)))].sort((a, b) => a - b);
}

/** Nearest grid point to `t` within [lo, hi]; null when none lies in the range. */
export function nearestIn(points: number[], t: number, lo: number, hi: number): number | null {
  let best: number | null = null;
  for (const p of points) {
    if (p < lo || p > hi) continue;
    if (best === null || Math.abs(p - t) < Math.abs(best - t)) best = p;
  }
  return best;
}

export type Moment = { start_ms: number; end_ms: number; score: number };

/** What the auto-cut knows about each clip. */
export type ClipFacts = {
  /** Source length; null = unknown (the clip is never extended then). */
  sourceDuration: number | null;
  /** Interesting moments in source time (from the analysis), best first or any order. */
  moments?: Moment[];
  /** Mean energy 0..1 (loudness/action), used to rearrange by energy. */
  energy?: number;
};

export type BeatCutOptions = {
  unit: CutUnit;
  /** `energy`: the most energetic clips land in the strongest parts of the music. */
  order: 'keep' | 'energy';
  /** Move each clip's in-point so its best moment starts on the cut. Default: true for unit `energy`. */
  alignMoments?: boolean;
  /** Shortest clip (ms). Default 400. */
  minClipMs?: number;
  /** End of the music on the timeline: the last clip ends exactly there (later clips are dropped). */
  endMs?: number | null;
};

export type BeatCutResult = { clips: Clip[]; cuts: number[]; snapped: number; dropped: number };

function clipLen(c: Clip): number {
  const speed = c.speed ?? 1;
  return c.out_ms > c.in_ms && speed > 0 ? (c.out_ms - c.in_ms) / speed : 0;
}

/** Source in-point that puts the best moment inside [in, in+len·speed] right at the start (bounded). */
export function alignToMoment(clip: Clip, facts: ClipFacts | undefined, lenMs: number): number {
  const speed = clip.speed ?? 1;
  const span = lenMs * speed;
  const best = [...(facts?.moments ?? [])].sort((a, b) => b.score - a.score)[0];
  if (!best) return clip.in_ms;
  const max = facts?.sourceDuration ? Math.max(0, facts.sourceDuration - span) : clip.in_ms;
  // A little lead-in (one fifth of the segment) so the action does not start on the very first frame.
  const want = best.start_ms - Math.min(span * 0.2, 400);
  return Math.round(Math.min(max, Math.max(0, want)));
}

/**
 * Re-times the clip sequence so every cut lands on the music grid. Clip lengths change as little as
 * possible: each cut goes to the nearest grid point; a clip is only extended into source material it has.
 */
export function beatCut(clips: Clip[], facts: (ClipFacts | undefined)[], grid: TimelineGrid, opts: BeatCutOptions): BeatCutResult {
  const minClip = opts.minClipMs ?? 400;
  const align = opts.alignMoments ?? opts.unit === 'energy';
  const points = cutGrid(grid, opts.unit);
  let order = clips.map((_, i) => i);
  if (opts.order === 'energy' && clips.length > 1) order = keepSourceOrder(energyOrder(clips, facts, grid), clips);

  const out: Clip[] = [];
  const cuts: number[] = [];
  let cursor = 0;
  let snapped = 0;
  let dropped = 0;
  for (let k = 0; k < order.length; k++) {
    const i = order[k]!;
    const clip = clips[i]!;
    const f = facts[i];
    const speed = clip.speed ?? 1;
    if (opts.endMs != null && cursor >= opts.endMs - minClip / 2) {
      dropped++;
      continue;
    }
    const want = clipLen(clip);
    let inMs = clip.in_ms;
    // Longest this clip can become from its in-point.
    const srcMax = f?.sourceDuration ?? clip.out_ms;
    let maxLen = Math.max(want, (srcMax - inMs) / speed);
    if (align) {
      inMs = alignToMoment(clip, f, want);
      maxLen = Math.max(minClip, ((f?.sourceDuration ?? Math.max(clip.out_ms, inMs + want * speed)) - inMs) / speed);
    }
    const isLast = k === order.length - 1 || (opts.endMs != null && cursor + want >= opts.endMs);
    let end: number | null;
    if (isLast && opts.endMs != null) {
      end = cursor + Math.min(maxLen, opts.endMs - cursor);
    } else {
      end = nearestIn(points, cursor + want, cursor + minClip, cursor + maxLen);
      if (end !== null) snapped++;
    }
    const len = Math.max(minClip, (end ?? cursor + want) - cursor);
    const outMs = Math.round(inMs + len * speed);
    out.push({ ...clip, in_ms: Math.round(inMs), out_ms: outMs, transition_in: null });
    cursor += Math.round(len);
    if (k < order.length - 1) cuts.push(cursor);
  }
  if (cuts.length && cuts[cuts.length - 1] === cursor) cuts.pop();
  return { clips: out, cuts, snapped, dropped };
}

/**
 * Clip order for `order: 'energy'`: lay the clips out in their current order to find the music energy at
 * each slot, then give the most energetic clips the most energetic slots.
 */
export function energyOrder(clips: Clip[], facts: (ClipFacts | undefined)[], grid: TimelineGrid): number[] {
  let t = 0;
  const slotWeight = clips.map((c) => {
    const mid = t + clipLen(c) / 2;
    t += clipLen(c);
    return sectionEnergy(sectionAt(grid, mid)?.kind) + mid * 1e-9; // later wins ties: builds toward the end
  });
  const clipEnergy = clips.map((_, i) => facts[i]?.energy ?? Math.max(0, ...(facts[i]?.moments ?? []).map((m) => m.score)));
  const slots = slotWeight.map((w, i) => ({ w, i })).sort((a, b) => b.w - a.w);
  const ranked = clipEnergy.map((e, i) => ({ e, i })).sort((a, b) => b.e - a.e || a.i - b.i);
  const result = new Array<number>(clips.length);
  slots.forEach((s, rank) => (result[s.i] = ranked[rank]!.i));
  return result;
}

/**
 * Several segments of one source keep their original order (the slots they got stay, only who fills them is sorted):
 * someone speaking in a clip must not answer before the question, and the subtitles stay chronological.
 * `clips` must list each source's segments in source order (as segment picking and the timeline do).
 */
export function keepSourceOrder(order: number[], clips: Clip[]): number[] {
  const bySource = new Map<string, number[]>();
  order.forEach((clipIndex, slot) => {
    const key = JSON.stringify(clips[clipIndex]!.source);
    bySource.set(key, [...(bySource.get(key) ?? []), slot]);
  });
  const result = [...order];
  for (const slots of bySource.values()) {
    const members = slots.map((slot) => order[slot]!).sort((a, b) => a - b);
    slots.forEach((slot, n) => (result[slot] = members[n]!));
  }
  return result;
}

// ---------------------------------------------------------------------------------------------------------
// Segment picking ("Aus Clips erstellen")
// ---------------------------------------------------------------------------------------------------------

export type ClipCandidate = {
  /** Index of the input clip. */
  clip: number;
  durationMs: number;
  moments: Moment[];
  /** Sharpness per moment index (variance of the Laplacian); missing = unknown. */
  sharpness?: (number | null)[];
};

export type Segment = { clip: number; in_ms: number; out_ms: number; score: number };

export type PickOptions = {
  targetMs: number;
  /** Segment length bounds (ms). Defaults 1200 / 5000. */
  minMs?: number;
  maxMs?: number;
  /** `input`: keep the order of the input clips (then time); `score`: best first. */
  order?: 'input' | 'score';
};

/** 0.3 (blurry) … 1 (crisp) from the variance of the Laplacian; unknown = 0.8. */
export function sharpnessFactor(v: number | null | undefined): number {
  if (v === null || v === undefined || !Number.isFinite(v)) return 0.8;
  if (v < 50) return 0.3;
  return Math.min(1, 0.55 + (0.45 * (v - 50)) / 250);
}

function overlaps(a: { in_ms: number; out_ms: number }, b: { in_ms: number; out_ms: number }, gap: number) {
  return a.in_ms < b.out_ms + gap && b.in_ms < a.out_ms + gap;
}

/**
 * Picks the best segments from several clips to fill `targetMs`: scores = moment score × sharpness, no two
 * segments of the same clip overlap or nearly touch (no duplicates), every clip gets one segment before any
 * clip gets a second, and clips without moments contribute their middle.
 */
export function pickSegments(candidates: ClipCandidate[], opts: PickOptions): Segment[] {
  const minMs = opts.minMs ?? 1200;
  const maxMs = Math.max(minMs, opts.maxMs ?? 5000);
  type Cand = Segment & { round: number };
  const pool: Cand[] = [];
  for (const c of candidates) {
    if (c.durationMs < Math.min(minMs, 500)) continue;
    const moments = c.moments.length ? c.moments : [{ start_ms: Math.max(0, c.durationMs / 2 - maxMs / 2), end_ms: Math.min(c.durationMs, c.durationMs / 2 + maxMs / 2), score: 0.3 }];
    moments.forEach((m, mi) => {
      const len = Math.min(maxMs, Math.max(minMs, m.end_ms - m.start_ms), c.durationMs);
      const mid = (m.start_ms + m.end_ms) / 2;
      const start = Math.round(Math.min(Math.max(0, mid - len / 2), c.durationMs - len));
      pool.push({ clip: c.clip, in_ms: start, out_ms: Math.round(start + len), score: m.score * sharpnessFactor(c.sharpness?.[mi]), round: 0 });
    });
  }
  pool.sort((a, b) => b.score - a.score);
  const chosen: Segment[] = [];
  let total = 0;
  const perClip = new Map<number, number>();
  // Round 0: best segment per clip; then further rounds while the target is not filled.
  for (let round = 0; total < opts.targetMs && round < 50; round++) {
    let added = false;
    for (const s of pool) {
      if (total >= opts.targetMs) break;
      if ((perClip.get(s.clip) ?? 0) !== round) continue;
      if (chosen.some((c) => c.clip === s.clip && overlaps(c, s, 500))) continue;
      chosen.push({ clip: s.clip, in_ms: s.in_ms, out_ms: s.out_ms, score: s.score });
      perClip.set(s.clip, round + 1);
      total += s.out_ms - s.in_ms;
      added = true;
    }
    if (!added) break;
  }
  if (opts.order === 'score') return chosen.sort((a, b) => b.score - a.score);
  return chosen.sort((a, b) => a.clip - b.clip || a.in_ms - b.in_ms);
}

// ---------------------------------------------------------------------------------------------------------
// Beat markers and sound design
// ---------------------------------------------------------------------------------------------------------

export type BeatMarker = { at_ms: number; kind: MarkerKind; label: string; score: number; status: 'accepted' };

/** Beat-grid markers for the timeline; downbeats get `score` 1 and a bar number, other beats 0.4. */
export function beatMarkers(grid: TimelineGrid, totalMs: number): BeatMarker[] {
  const bars = new Set(grid.bars);
  let bar = 0;
  return grid.beats
    .filter((t) => t >= 0 && t <= totalMs)
    .map((t) => {
      const down = bars.has(t);
      if (down) bar++;
      return { at_ms: t, kind: 'beat' as const, label: down ? `Takt ${bar}` : 'Beat', score: down ? 1 : 0.4, status: 'accepted' as const };
    });
}

/** Timeline times of the cuts between clips (no 0, no end). */
export function cutTimes(clips: Clip[]): number[] {
  const out: number[] = [];
  let t = 0;
  clips.forEach((c, i) => {
    const len = clipLen(c);
    const fade = i > 0 && c.transition_in?.kind === 'crossfade' ? Math.min(c.transition_in.duration_ms ?? 0, len) : 0;
    t = Math.max(0, t - fade);
    if (i > 0) out.push(Math.round(t));
    t += len;
  });
  return out;
}

export type SoundDesignOptions = {
  /** Effect at every cut (null = none). */
  cut: SfxKind | null;
  /** Effect where a text overlay appears (null = none). */
  text: SfxKind | null;
  /** A riser building up to the strongest cut (the drop), when the video is long enough. */
  riserToDrop: boolean;
  /** 0..1: loudness, and at low values only every other cut gets an effect. */
  intensity: number;
};

/** Gain in dB for an intensity 0..1 (-20 … -4 dB). */
export const sfxGain = (intensity: number) => Math.round(-20 + 16 * Math.min(1, Math.max(0, intensity)));

/**
 * Sound-effect markers for cuts and text overlays. Effects closer than 250 ms to an earlier one are skipped;
 * `drop` (the cut with the highest score, e.g. the biggest energy jump) gets the riser.
 */
export function soundDesignMarkers(
  cuts: number[],
  overlays: Pick<Overlay, 'kind' | 'start_ms'>[],
  totalMs: number,
  opts: SoundDesignOptions,
  drop?: number | null,
): SfxMarker[] {
  const gain = sfxGain(opts.intensity);
  const events: SfxMarker[] = [];
  const sparse = opts.intensity < 0.35;
  if (opts.cut) cuts.filter((_, i) => !sparse || i % 2 === 0).forEach((at) => events.push({ at_ms: at, kind: opts.cut!, gain_db: gain }));
  if (opts.text) overlays.filter((o) => o.kind === 'text').forEach((o) => events.push({ at_ms: o.start_ms, kind: opts.text!, gain_db: gain - 2 }));
  if (opts.riserToDrop && drop != null && drop > 2500) {
    events.push({ at_ms: drop, kind: 'riser', length_ms: Math.min(4000, drop), gain_db: gain - 3 });
    if (!opts.cut || opts.cut !== 'impact') events.push({ at_ms: drop, kind: 'impact', gain_db: gain });
  }
  events.sort((a, b) => a.at_ms - b.at_ms);
  const out: SfxMarker[] = [];
  for (const e of events) {
    if (e.at_ms < 0 || e.at_ms > totalMs) continue;
    const near = out.find((o) => Math.abs(o.at_ms - e.at_ms) < 250);
    // Risers end at their marker and may share it with the impact that follows.
    if (near && !(e.kind === 'riser' || near.kind === 'riser')) continue;
    out.push(e);
  }
  return out;
}

/** Stable signature of what the sound design depends on (to regenerate when cuts change). */
export function soundDesignKey(p: Project, opts: SoundDesignOptions): string {
  const texts = (p.overlays ?? []).filter((o) => o.kind === 'text').map((o) => o.start_ms);
  return JSON.stringify([cutTimes(p.video ?? []), texts, opts]);
}
