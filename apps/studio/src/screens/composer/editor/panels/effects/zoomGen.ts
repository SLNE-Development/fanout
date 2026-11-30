/**
 * Automatic zoom effects (pure): find emphasised moments and turn them into zoom keyframes.
 *
 * Moments come from loudness peaks of the clip's audio, emphasised words in the subtitles and beat/highlight
 * markers. Styles:
 * - `gentle` ("Sanft"): a slow push-in on the moment, held briefly, then a slow pull-back;
 * - `punch` ("Punch-In"): a hard cut to a closer framing on the moment and back after a while;
 * - `kenburns` ("Ken Burns"): one slow, continuous zoom across the whole clip (alternating in/out).
 *
 * The jump-cut mode alternates a constant punch-in between consecutive cuts of the same recording, so jump cuts
 * look intentional.
 */
import type { Clip, Cue, Marker, Project, ZoomKeyframe } from '../../../../../lib/project';
import { clamp, round4 } from './keyframes';

export type ZoomStyle = 'gentle' | 'punch' | 'kenburns';
/** An emphasised moment; `t` in the time base of the caller, `strength` 0..1. */
export type Emphasis = { t: number; strength: number };

/** The part of the engine's energy envelope the peak finder needs. */
export type EnergyEnvelopeLike = { hop_ms: number; normalized: number[] };

export const ZOOM_STYLE_LABEL: Record<ZoomStyle, string> = { gentle: 'Sanft', punch: 'Punch-In', kenburns: 'Ken Burns' };

/** Largest extra zoom at intensity 1 per style (scale = 1 + amount × intensity × strength). */
const AMOUNT: Record<ZoomStyle, number> = { gentle: 0.22, punch: 0.3, kenburns: 0.18 };

// ---------------------------------------------------------------------------------------------------------
// Finding moments
// ---------------------------------------------------------------------------------------------------------

/**
 * Loudness peaks inside `[inMs, outMs]` (source time): local maxima of the smoothed energy that stand out from
 * the clip's average, at least `minGapMs` apart, at most `perMinute` per minute.
 */
export function energyPeaks(env: EnergyEnvelopeLike, inMs: number, outMs: number, opts: { minGapMs?: number; perMinute?: number } = {}): Emphasis[] {
  const hop = env.hop_ms;
  if (!(hop > 0) || outMs <= inMs) return [];
  const a = Math.max(0, Math.floor(inMs / hop));
  const b = Math.min(env.normalized.length, Math.ceil(outMs / hop));
  if (b - a < 5) return [];
  const raw = env.normalized.slice(a, b);
  // Moving average over ~250 ms.
  const r = Math.max(1, Math.round(125 / hop));
  const smooth = raw.map((_, i) => {
    let s = 0;
    let n = 0;
    for (let j = Math.max(0, i - r); j <= Math.min(raw.length - 1, i + r); j++) {
      s += raw[j]!;
      n++;
    }
    return s / n;
  });
  const mean = smooth.reduce((s, v) => s + v, 0) / smooth.length;
  const sd = Math.sqrt(smooth.reduce((s, v) => s + (v - mean) ** 2, 0) / smooth.length);
  const threshold = Math.max(0.3, mean + 0.75 * sd);
  const candidates: Emphasis[] = [];
  for (let i = 1; i < smooth.length - 1; i++) {
    const v = smooth[i]!;
    if (v >= threshold && v >= smooth[i - 1]! && v > smooth[i + 1]!) {
      // Middle of a plateau of equal values.
      let j = i;
      while (j > 0 && smooth[j - 1] === v) j--;
      candidates.push({ t: (a + Math.round((i + j) / 2)) * hop, strength: v });
    }
  }
  const max = Math.max(...candidates.map((c) => c.strength), 1e-6);
  const scaled = candidates.map((c) => ({ t: c.t, strength: 0.5 + 0.5 * (c.strength / max) }));
  const limit = Math.max(1, Math.ceil(((outMs - inMs) / 60_000) * (opts.perMinute ?? 10)));
  return spaced(scaled, opts.minGapMs ?? 2000, limit);
}

const EMPHASIS_WORDS = new Set([
  'achtung', 'wichtig', 'niemals', 'nie', 'immer', 'wirklich', 'unglaublich', 'krass', 'genau', 'wow', 'mega', 'absolut', 'sofort', 'endlich',
  'geheim', 'trick', 'fehler', 'stopp', 'never', 'always', 'really', 'important', 'secret',
]);

/** Emphasised words in subtitle cues (timeline time): exclamations, CAPS, strong words, words after a pause. */
export function emphasisFromCues(cues: Cue[] | undefined): Emphasis[] {
  const out: Emphasis[] = [];
  let lastEnd = -Infinity;
  for (const cue of cues ?? []) {
    const words = cue.words?.length ? cue.words : [{ start_ms: cue.start_ms, end_ms: cue.end_ms, text: cue.text }];
    for (const w of words) {
      const text = w.text.trim();
      const bare = text.replace(/[^\p{L}\p{N}]/gu, '');
      let strength = 0;
      if (/!/.test(text)) strength = Math.max(strength, 0.9);
      if (bare.length >= 3 && bare === bare.toUpperCase() && /\p{Lu}/u.test(bare)) strength = Math.max(strength, 1);
      if (EMPHASIS_WORDS.has(bare.toLowerCase())) strength = Math.max(strength, 0.8);
      if (w.start_ms - lastEnd >= 700 && bare.length >= 4) strength = Math.max(strength, 0.6);
      if (strength > 0) out.push({ t: w.start_ms, strength });
      lastEnd = w.end_ms;
    }
  }
  return out;
}

/** Beat (downbeats preferred) and highlight markers that were not rejected (timeline time). */
export function emphasisFromMarkers(markers: Marker[] | undefined): Emphasis[] {
  const list = (markers ?? []).filter((m) => m.status !== 'rejected');
  const beats = list.filter((m) => m.kind === 'beat');
  const downbeats = beats.filter((m) => m.label === 'Taktanfang');
  const useBeats = downbeats.length >= 2 ? downbeats : beats;
  return [
    ...useBeats.map((m) => ({ t: m.at_ms, strength: 0.7 })),
    ...list.filter((m) => m.kind === 'highlight').map((m) => ({ t: m.at_ms, strength: 1 })),
  ];
}

/** Strongest moments first, at least `minGapMs` apart, at most `limit`; returned in time order. */
export function spaced(events: Emphasis[], minGapMs: number, limit = Infinity): Emphasis[] {
  const picked: Emphasis[] = [];
  for (const e of [...events].sort((a, b) => b.strength - a.strength || a.t - b.t)) {
    if (picked.length >= limit) break;
    if (picked.every((p) => Math.abs(p.t - e.t) >= minGapMs)) picked.push(e);
  }
  return picked.sort((a, b) => a.t - b.t);
}

// ---------------------------------------------------------------------------------------------------------
// Keyframes
// ---------------------------------------------------------------------------------------------------------

export type ZoomOptions = {
  style: ZoomStyle;
  /** 0..1 */
  intensity: number;
  /** Zoom centre on the frame (default middle). */
  center?: { x: number; y: number };
  /** Position of the clip in the timeline (alternates the Ken Burns direction). */
  index?: number;
  /** Source ms per timeline ms (clip speed): keeps durations constant on the timeline. */
  speed?: number;
};

/**
 * Zoom keyframes for one clip (source times `inMs..outMs`) from moments in source time. Returns an empty list
 * when nothing would change.
 */
export function zoomKeyframes(inMs: number, outMs: number, events: Emphasis[], opts: ZoomOptions): ZoomKeyframe[] {
  const len = outMs - inMs;
  const intensity = clamp(opts.intensity, 0, 1);
  if (len <= 0 || intensity <= 0) return [];
  const sp = opts.speed ?? 1;
  const cx = round4(opts.center?.x ?? 0.5);
  const cy = round4(opts.center?.y ?? 0.5);
  const key = (at: number, scale: number, easing: ZoomKeyframe['easing']): ZoomKeyframe => ({
    at_ms: Math.round(clamp(at, inMs, outMs)),
    scale: round4(clamp(scale, 1, 5)),
    center_x: cx,
    center_y: cy,
    easing,
  });
  const peak = (strength: number) => 1 + AMOUNT[opts.style] * intensity * clamp(strength, 0.3, 1);

  if (opts.style === 'kenburns') {
    const s = peak(1);
    const zoomIn = (opts.index ?? 0) % 2 === 0;
    return [key(inMs, zoomIn ? 1 : s, 'linear'), key(outMs, zoomIn ? s : 1, 'linear')];
  }

  const inside = events.filter((e) => e.t >= inMs + 150 * sp && e.t <= outMs - 300 * sp).sort((a, b) => a.t - b.t);
  if (inside.length === 0) return [];
  const keys: ZoomKeyframe[] = [key(inMs, 1, 'smooth')];

  if (opts.style === 'punch') {
    const holdMs = 1600 * sp;
    for (let i = 0; i < inside.length; i++) {
      const e = inside[i]!;
      const next = inside[i + 1];
      const prev = keys[keys.length - 1]!;
      if (e.t <= prev.at_ms) continue;
      keys.push(key(e.t, peak(e.strength), 'hold'));
      const back = Math.min(e.t + holdMs, next ? next.t - 200 * sp : outMs);
      if (back - e.t >= 400 * sp && back < outMs) keys.push(key(back, 1, 'hold'));
    }
    return tidy(keys);
  }

  // gentle
  const rise = 500 * sp;
  const hold = 900 * sp;
  const fall = 800 * sp;
  for (let i = 0; i < inside.length; i++) {
    const e = inside[i]!;
    const next = inside[i + 1];
    const prev = keys[keys.length - 1]!;
    const riseStart = Math.max(prev.at_ms, e.t - rise);
    if (riseStart > prev.at_ms) keys.push(key(riseStart, prev.scale, 'smooth'));
    keys.push(key(e.t, peak(e.strength), 'smooth'));
    const holdEnd = e.t + hold;
    // The next moment comes before we would be back: stay in and move on from here.
    if (next && next.t - rise <= holdEnd + fall) continue;
    if (holdEnd + fall <= outMs) {
      keys.push(key(holdEnd, peak(e.strength), 'smooth'));
      keys.push(key(holdEnd + fall, 1, 'smooth'));
    }
  }
  return tidy(keys);
}

/** Sorted, no two keys at the same time, nothing redundant at the start. */
function tidy(keys: ZoomKeyframe[]): ZoomKeyframe[] {
  const out: ZoomKeyframe[] = [];
  for (const k of [...keys].sort((a, b) => a.at_ms - b.at_ms)) {
    const prev = out[out.length - 1];
    if (prev && prev.at_ms === k.at_ms) out[out.length - 1] = k;
    else out.push(k);
  }
  return out.every((k) => k.scale === 1) ? [] : out;
}

/** Clips that continue the previous clip's recording without a transition (a jump cut). */
export function isJumpCut(prev: Clip | undefined, clip: Clip): boolean {
  if (!prev || clip.transition_in?.kind === 'crossfade') return false;
  const a = prev.source;
  const b = clip.source;
  if (a.kind !== b.kind) return false;
  return a.kind === 'path' ? a.path === (b as { path: string }).path : a.id === (b as { id: string }).id;
}

/**
 * Jump-cut mode: inside every run of jump cuts, every second clip gets a constant punch-in (scale
 * 1.1–1.3 by intensity) and the others none. Clips outside jump-cut runs are left alone.
 * Returns the new project and how many clips changed.
 */
export function applyJumpCutZoom(p: Project, intensity: number, center?: { x: number; y: number }): { project: Project; changed: number } {
  const video = p.video ?? [];
  const scale = round4(1 + 0.1 + 0.2 * clamp(intensity, 0, 1));
  let changed = 0;
  let run = 0;
  const next = video.map((clip, i) => {
    const jump = isJumpCut(video[i - 1], clip);
    const startsRun = !jump && i + 1 < video.length && isJumpCut(clip, video[i + 1]!);
    if (jump) run++;
    else run = 0;
    if (!jump && !startsRun) return clip;
    changed++;
    if (run % 2 === 1) {
      return { ...clip, zoom: [{ at_ms: clip.in_ms, scale, center_x: round4(center?.x ?? 0.5), center_y: round4(center?.y ?? 0.4), easing: 'hold' as const }] };
    }
    const rest: Clip = { ...clip };
    delete rest.zoom;
    return rest;
  });
  return { project: { ...p, video: next }, changed };
}
