/**
 * Auto-reframe camera path (pure): turns noisy per-frame subject positions into a calm crop path, the way a
 * camera operator would follow a person.
 *
 * 1. Shots: the clip is split at scene changes; every shot starts fresh and the crop jumps at the cut.
 * 2. Cleaning: gaps (no face, no motion) hold the last known position, outliers are removed with a median filter.
 * 3. Dead zone: the crop stays put while the subject moves inside a zone around the crop centre. Only when the
 *    subject has been outside it for a moment does the "camera" pan – one eased move to the new position.
 *
 * The result has few keyframes: two keys with the same value are a hold, two keys with different values are an
 * eased move (the renderer eases crop keys with smoothstep, which is exactly a start-stop pan).
 */
import type { CropKeyframe } from '../../../../../lib/project';
import { clamp, round4 } from './keyframes';

/** Subject position in one sampled frame; `x`/`y` are normalised centre coordinates, null = nothing found. */
export type FrameSample = { t: number; x: number | null; y: number | null; source?: 'face' | 'motion' | 'none' };

export type CropPathOptions = {
  /** Crop window size (normalised, constant). */
  w: number;
  h: number;
  /** Clip source range; keys are placed inside it. */
  inMs: number;
  outMs: number;
  /** Scene changes in source ms. */
  cuts?: number[];
  /** Allowed offset of the subject from the crop centre, as a fraction of the crop size (default 0.12). */
  deadZone?: number;
  /** The subject must stay outside the dead zone this long before the camera moves (default 400 ms). */
  confirmMs?: number;
  /** Pan speed in crop widths per second (default 0.9) and limits of one move. */
  speed?: number;
  minMoveMs?: number;
  maxMoveMs?: number;
  /** Median filter width in samples (odd, default 5). */
  median?: number;
};

type Pos = { x: number; y: number };

export function cropPathFromSamples(samples: FrameSample[], opts: CropPathOptions): CropKeyframe[] {
  const { w, h, inMs, outMs } = opts;
  if (!(outMs > inMs)) return [];
  const deadZone = opts.deadZone ?? 0.12;
  const confirmMs = opts.confirmMs ?? 400;
  const speed = opts.speed ?? 0.9;
  const minMove = opts.minMoveMs ?? 350;
  const maxMove = opts.maxMoveMs ?? 1500;
  const medianWidth = Math.max(1, (opts.median ?? 5) | 1);

  const cuts = [...new Set((opts.cuts ?? []).map(Math.round))].filter((c) => c > inMs + 1 && c < outMs).sort((a, b) => a - b);
  const bounds = [inMs, ...cuts, outMs];
  const sorted = samples.filter((s) => s.t >= inMs && s.t <= outMs).sort((a, b) => a.t - b.t);
  const toCorner = (cx: number, cy: number): Pos => ({ x: clamp(cx - w / 2, 0, 1 - w), y: clamp(cy - h / 2, 0, 1 - h) });
  const centre = toCorner(0.5, 0.5);
  const keys: CropKeyframe[] = [];
  const push = (t: number, p: Pos) => keys.push({ at_ms: Math.round(t), x: round4(p.x), y: round4(p.y), w, h });

  for (let s = 0; s < bounds.length - 1; s++) {
    const start = bounds[s]!;
    const end = bounds[s + 1]!;
    const last = s === bounds.length - 2;
    const shot = sorted.filter((x) => x.t >= start && (last ? x.t <= end : x.t < end));
    const targets = medianFilter(fillGaps(shot, centre, toCorner), medianWidth);

    // Start where the subject is during the first moments of the shot.
    const head = targets.slice(0, Math.min(5, targets.length));
    let cam: Pos = head.length ? { x: median(head.map((p) => p.pos.x)), y: median(head.map((p) => p.pos.y)) } : centre;
    push(start, cam);

    let pendingSince: number | null = null;
    let busyUntil = start;
    for (let i = 0; i < targets.length; i++) {
      const { t, pos } = targets[i]!;
      if (t < busyUntil) continue;
      const off = Math.max(Math.abs(pos.x - cam.x) / w, Math.abs(pos.y - cam.y) / h);
      if (off <= deadZone) {
        pendingSince = null;
        continue;
      }
      pendingSince ??= t;
      // Big jumps (another person, a new position) are confirmed faster than small drifts.
      const needed = off > deadZone * 3 ? confirmMs / 2 : confirmMs;
      if (t - pendingSince < needed) continue;
      // Settle on where the subject is over the next moment, not on a single frame.
      const ahead = targets.filter((p) => p.t >= t && p.t <= t + confirmMs);
      const goal: Pos = { x: median(ahead.map((p) => p.pos.x)), y: median(ahead.map((p) => p.pos.y)) };
      const dist = Math.max(Math.abs(goal.x - cam.x) / w, Math.abs(goal.y - cam.y) / h);
      if (dist <= deadZone / 2) {
        pendingSince = null;
        continue;
      }
      const moveStart = Math.max(busyUntil, pendingSince);
      const dur = clamp((dist / speed) * 1000, minMove, maxMove);
      const moveEnd = Math.min(moveStart + dur, last ? end : end - 1);
      if (moveEnd - moveStart < 60) break;
      push(moveStart, cam);
      cam = goal;
      push(moveEnd, cam);
      busyUntil = moveEnd;
      pendingSince = null;
    }
    // Hold until the end of the shot (one ms before a cut, so the next shot jumps).
    push(last ? end : end - 1, cam);
  }
  return simplify(keys);
}

/** Holds the last known position over gaps; leading gaps take the first known one, empty shots the centre. */
function fillGaps(shot: FrameSample[], fallback: Pos, toCorner: (cx: number, cy: number) => Pos): { t: number; pos: Pos }[] {
  const firstKnown = shot.find((s) => s.x !== null && s.y !== null);
  let prev: Pos = firstKnown ? toCorner(firstKnown.x!, firstKnown.y!) : fallback;
  return shot.map((s) => {
    if (s.x !== null && s.y !== null && Number.isFinite(s.x) && Number.isFinite(s.y)) prev = toCorner(s.x, s.y);
    return { t: s.t, pos: prev };
  });
}

function medianFilter(points: { t: number; pos: Pos }[], width: number): { t: number; pos: Pos }[] {
  if (width <= 1 || points.length < 3) return points;
  const half = Math.floor(width / 2);
  return points.map((p, i) => {
    const win = points.slice(Math.max(0, i - half), i + half + 1);
    return { t: p.t, pos: { x: median(win.map((q) => q.pos.x)), y: median(win.map((q) => q.pos.y)) } };
  });
}

export function median(values: number[]): number {
  if (values.length === 0) return 0;
  const s = [...values].sort((a, b) => a - b);
  const m = s.length >> 1;
  return s.length % 2 ? s[m]! : (s[m - 1]! + s[m]!) / 2;
}

/** Drops keys that sit in the middle of a hold (three equal positions in a row) and exact duplicates. */
export function simplify(keys: CropKeyframe[]): CropKeyframe[] {
  const same = (a: CropKeyframe, b: CropKeyframe) => a.x === b.x && a.y === b.y;
  const out: CropKeyframe[] = [];
  for (const k of keys) {
    const prev = out[out.length - 1];
    if (prev && prev.at_ms === k.at_ms && same(prev, k)) continue;
    const before = out[out.length - 2];
    if (prev && before && same(before, prev) && same(prev, k)) out[out.length - 1] = k;
    else out.push(k);
  }
  return out;
}

/** Sample times for a clip: about `fps` per second, at most `maxSamples`. */
export function sampleTimes(inMs: number, outMs: number, fps = 6, maxSamples = 900): number[] {
  const len = Math.max(0, outMs - inMs);
  if (len === 0) return [];
  const step = Math.max(1000 / fps, len / maxSamples);
  const out: number[] = [];
  for (let t = inMs + step / 2; t < outMs; t += step) out.push(Math.round(t));
  return out;
}

/**
 * Picks the subject among detected faces: big, confident faces win, and a face close to the previous subject is
 * preferred so the crop does not hop between two people.
 */
export function pickFace(faces: { x: number; y: number; w: number; h: number; score: number }[], previous: Pos | null): Pos | null {
  let best: { p: Pos; v: number } | null = null;
  for (const f of faces) {
    if (f.score < 0.5) continue;
    const c = { x: f.x + f.w / 2, y: f.y + f.h / 2 };
    const near = previous ? 1 - 0.6 * Math.min(1, Math.hypot(c.x - previous.x, c.y - previous.y) / 0.35) : 1;
    const v = f.w * f.h * f.score * near;
    if (!best || v > best.v) best = { p: c, v };
  }
  return best?.p ?? null;
}

/**
 * Centre of change between two small grey frames (frame differencing), or null when nearly nothing moved.
 * `a`/`b` are luminance arrays of `width × height`.
 */
export function motionCentre(a: Uint8Array | Uint8ClampedArray, b: Uint8Array | Uint8ClampedArray, width: number, height: number, threshold = 24): Pos | null {
  let sx = 0;
  let sy = 0;
  let total = 0;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = y * width + x;
      const d = Math.abs(a[i]! - b[i]!);
      if (d < threshold) continue;
      sx += (x + 0.5) * d;
      sy += (y + 0.5) * d;
      total += d;
    }
  }
  // Less than ~0.5 % of the pixels changing clearly: treat as a still frame.
  if (total < width * height * threshold * 0.005 * 2) return null;
  return { x: sx / total / width, y: sy / total / height };
}
