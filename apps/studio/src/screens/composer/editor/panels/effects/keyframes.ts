/**
 * Keyframe maths shared by the effects (reframe crop, zoom) – pure functions that mirror the renderer in
 * `crates/media/src/render/graph.rs`, so the live preview shows what the render will produce:
 *
 * - values are constant before the first and after the last keyframe;
 * - between two keys the easing of the *later* key applies (`smooth` = smoothstep, `hold` = jump at the key);
 * - crop keys always ease `smooth`; the crop window is cut from the source and then scaled to cover the canvas;
 * - zoom applies after that on the canvas-sized frame: the visible window is `1/scale` wide around the centre,
 *   clamped to the frame.
 */
import type { Clip, CropKeyframe, Easing, Rect, ZoomKeyframe } from '../../../../../lib/project';

export type Key = { t: number; v: number; e: Easing };

function ease(e: Easing, p: number): number {
  if (e === 'linear') return p;
  if (e === 'hold') return 0;
  return p * p * (3 - 2 * p);
}

/** Piecewise value at `t` (same rules as `keyframe_expr`). */
export function interpolate(keys: Key[], t: number): number {
  if (keys.length === 0) return 0;
  const first = keys[0]!;
  if (keys.length === 1 || t < first.t) return first.v;
  for (let i = 1; i < keys.length; i++) {
    const k1 = keys[i]!;
    if (t < k1.t) {
      const k0 = keys[i - 1]!;
      const span = k1.t - k0.t;
      if (span <= 0 || k1.v === k0.v) return k0.v;
      return k0.v + (k1.v - k0.v) * ease(k1.e, (t - k0.t) / span);
    }
  }
  return keys[keys.length - 1]!.v;
}

/** Crop window at source time `t`, or null when the clip has no crop. */
export function cropAt(crop: CropKeyframe[] | undefined, t: number): Rect | null {
  const first = crop?.[0];
  if (!crop || !first) return null;
  const x = interpolate(
    crop.map((k) => ({ t: k.at_ms, v: k.x, e: 'smooth' as const })),
    t,
  );
  const y = interpolate(
    crop.map((k) => ({ t: k.at_ms, v: k.y, e: 'smooth' as const })),
    t,
  );
  return { x: clamp(x, 0, 1 - first.w), y: clamp(y, 0, 1 - first.h), w: first.w, h: first.h };
}

export type ZoomState = { scale: number; cx: number; cy: number };

/** Zoom at source time `t` (scale 1 when the clip has no zoom keys). */
export function zoomAt(zoom: ZoomKeyframe[] | undefined, t: number): ZoomState {
  if (!zoom?.length) return { scale: 1, cx: 0.5, cy: 0.5 };
  const keys = (sel: (k: ZoomKeyframe) => number) => zoom.map((k) => ({ t: k.at_ms, v: sel(k), e: k.easing ?? 'smooth' }));
  return {
    scale: interpolate(
      keys((k) => k.scale),
      t,
    ),
    cx: interpolate(
      keys((k) => k.center_x ?? 0.5),
      t,
    ),
    cy: interpolate(
      keys((k) => k.center_y ?? 0.5),
      t,
    ),
  };
}

/** Normalised size of a crop window with `targetAspect` (w/h) inside a source with `sourceAspect`. */
export function cropSize(sourceAspect: number, targetAspect: number): { w: number; h: number } {
  if (!(sourceAspect > 0) || !(targetAspect > 0)) return { w: 1, h: 1 };
  if (sourceAspect > targetAspect) return { w: round4(targetAspect / sourceAspect), h: 1 };
  return { w: 1, h: round4(sourceAspect / targetAspect) };
}

/**
 * Where the source video lands inside the canvas box, as fractions of the box (left, top, width, height):
 * the crop window (or the whole frame) scaled to cover the canvas, then the zoom window blown up to fill it.
 * Used to position the `<video>` element of the live preview.
 */
export function previewRect(sourceAspect: number, canvasAspect: number, crop: Rect | null, zoom: ZoomState): Rect {
  const c = crop ?? { x: 0, y: 0, w: 1, h: 1 };
  // Units: canvas box = canvasAspect × 1; source = sourceAspect × 1 before scaling.
  const s = Math.max(canvasAspect / (c.w * sourceAspect), 1 / c.h);
  const vw = sourceAspect * s;
  const vh = s;
  const left = -c.x * vw - (c.w * vw - canvasAspect) / 2;
  const top = -c.y * vh - (c.h * vh - 1) / 2;
  let rect: Rect = { x: left / canvasAspect, y: top, w: vw / canvasAspect, h: vh };
  const z = Math.max(1, zoom.scale);
  if (z > 1) {
    const l = clamp(zoom.cx - 1 / (2 * z), 0, 1 - 1 / z);
    const t = clamp(zoom.cy - 1 / (2 * z), 0, 1 - 1 / z);
    rect = { x: (rect.x - l) * z, y: (rect.y - t) * z, w: rect.w * z, h: rect.h * z };
  }
  return rect;
}

/** Where a video with `sourceAspect` sits inside a box with `boxAspect` with `object-fit: contain`. */
export function containRect(sourceAspect: number, boxAspect: number): Rect {
  if (sourceAspect > boxAspect) {
    const h = boxAspect / sourceAspect;
    return { x: 0, y: (1 - h) / 2, w: 1, h };
  }
  const w = sourceAspect / boxAspect;
  return { x: (1 - w) / 2, y: 0, w, h: 1 };
}

/** True when the clip has crop or zoom keyframes (the preview then has to mimic the renderer). */
export function hasFraming(clip: Clip): boolean {
  return !!clip.crop?.length || !!clip.zoom?.length;
}

/**
 * Inserts or replaces a keyframe at `at_ms` (within `toleranceMs`) and keeps the list sorted.
 */
export function upsertKey<K extends { at_ms: number }>(keys: K[] | undefined, key: K, toleranceMs: number): K[] {
  const rest = (keys ?? []).filter((k) => Math.abs(k.at_ms - key.at_ms) > toleranceMs);
  return [...rest, key].sort((a, b) => a.at_ms - b.at_ms);
}

/**
 * Keeps crop/zoom keyframes inside the clip's source range after a trim: keys outside are dropped and the
 * value at the new edge is kept as a key, so the visible motion does not change.
 */
export function fitKeyframesToClip(clip: Clip): Clip {
  const { in_ms: a, out_ms: b } = clip;
  const inside = (k: { at_ms: number }) => k.at_ms >= a && k.at_ms <= b;
  let next = clip;
  if (clip.crop?.length && !clip.crop.every(inside)) {
    const first = clip.crop[0]!;
    const at = (t: number): CropKeyframe => {
      const r = cropAt(clip.crop, t)!;
      return { at_ms: t, x: round4(r.x), y: round4(r.y), w: first.w, h: first.h };
    };
    const kept = clip.crop.filter(inside);
    const crop = [...(kept[0]?.at_ms === a ? [] : [at(a)]), ...kept, ...(kept[kept.length - 1]?.at_ms === b ? [] : [at(b)])];
    next = { ...next, crop: dedupeEdges(crop) };
  }
  if (clip.zoom?.length && !clip.zoom.every(inside)) {
    const at = (t: number): ZoomKeyframe => {
      const z = zoomAt(clip.zoom, t);
      return { at_ms: t, scale: round4(z.scale), center_x: round4(z.cx), center_y: round4(z.cy), easing: 'smooth' };
    };
    const kept = clip.zoom.filter(inside);
    const zoom = [...(kept[0]?.at_ms === a ? [] : [at(a)]), ...kept, ...(kept[kept.length - 1]?.at_ms === b ? [] : [at(b)])];
    next = { ...next, zoom: dedupeEdges(zoom) };
  }
  return next;
}

function dedupeEdges<K extends { at_ms: number }>(keys: K[]): K[] {
  return keys.filter((k, i) => i === 0 || k.at_ms !== keys[i - 1]!.at_ms || i === keys.length - 1);
}

export const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
export const round4 = (v: number) => Math.round(v * 10_000) / 10_000;
