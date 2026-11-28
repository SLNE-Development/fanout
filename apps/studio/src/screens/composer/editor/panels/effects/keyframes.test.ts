import { describe, expect, it } from 'vitest';
import { containRect, cropAt, fitKeyframesToClip, interpolate, previewRect, upsertKey, zoomAt } from './keyframes';

describe('interpolate (mirrors the renderer)', () => {
  const keys = [
    { t: 1000, v: 0, e: 'smooth' as const },
    { t: 2000, v: 1, e: 'smooth' as const },
    { t: 3000, v: 0.5, e: 'hold' as const },
    { t: 4000, v: 0.2, e: 'linear' as const },
  ];
  it('is constant outside the keys', () => {
    expect(interpolate(keys, 0)).toBe(0);
    expect(interpolate(keys, 5000)).toBe(0.2);
  });
  it('eases smooth, holds and interpolates linearly', () => {
    expect(interpolate(keys, 1500)).toBeCloseTo(0.5, 6);
    expect(interpolate(keys, 1250)).toBeCloseTo(0.15625, 6); // smoothstep(0.25)
    expect(interpolate(keys, 2999)).toBe(1);
    expect(interpolate(keys, 3000)).toBe(0.5);
    expect(interpolate(keys, 3500)).toBeCloseTo(0.35, 6);
  });
});

describe('crop and zoom at a time', () => {
  it('clamps the crop into the frame', () => {
    expect(cropAt([{ at_ms: 0, x: 0.9, y: 0, w: 0.3, h: 1 }], 10)).toEqual({ x: 0.7, y: 0, w: 0.3, h: 1 });
    expect(cropAt(undefined, 0)).toBeNull();
  });
  it('uses zoom defaults', () => {
    expect(zoomAt([], 0)).toEqual({ scale: 1, cx: 0.5, cy: 0.5 });
    expect(zoomAt([{ at_ms: 0, scale: 2 }], 100)).toEqual({ scale: 2, cx: 0.5, cy: 0.5 });
  });
});

describe('previewRect', () => {
  const none = { scale: 1, cx: 0.5, cy: 0.5 };
  it('covers like the renderer without a crop', () => {
    // 16:9 into 9:16: video is 3.16 boxes wide, centred.
    const r = previewRect(16 / 9, 9 / 16, null, none);
    expect(r.h).toBeCloseTo(1, 6);
    expect(r.w).toBeCloseTo(16 / 9 / (9 / 16), 6);
    expect(r.x).toBeCloseTo(-(r.w - 1) / 2, 6);
  });
  it('shows exactly the crop window', () => {
    const r = previewRect(16 / 9, 9 / 16, { x: 0.1, y: 0, w: 0.31640625, h: 1 }, none);
    // The crop's left edge sits at the box's left edge, its right edge at the right edge.
    expect(r.x + 0.1 * r.w).toBeCloseTo(0, 4);
    expect(r.x + (0.1 + 0.31640625) * r.w).toBeCloseTo(1, 4);
  });
  it('zooms around the centre and clamps at the edges', () => {
    const r = previewRect(1, 1, null, { scale: 2, cx: 0.5, cy: 0.5 });
    expect(r).toEqual({ x: -0.5, y: -0.5, w: 2, h: 2 });
    const edge = previewRect(1, 1, null, { scale: 2, cx: 0, cy: 1 });
    expect(edge.x).toBeCloseTo(0, 9);
    expect(edge.y).toBeCloseTo(-1, 9);
  });
  it('containRect letterboxes', () => {
    expect(containRect(16 / 9, 9 / 16).w).toBe(1);
    expect(containRect(9 / 16, 16 / 9).h).toBe(1);
  });
});

describe('keyframe editing', () => {
  it('upsertKey replaces close keys and sorts', () => {
    const keys = upsertKey([{ at_ms: 0 }, { at_ms: 1000 }, { at_ms: 2000 }], { at_ms: 1010 }, 20);
    expect(keys.map((k) => k.at_ms)).toEqual([0, 1010, 2000]);
  });

  it('fitKeyframesToClip keeps the motion after a trim', () => {
    const clip = {
      source: { kind: 'path' as const, path: 'a.mp4' },
      in_ms: 1000,
      out_ms: 3000,
      crop: [
        { at_ms: 0, x: 0, y: 0, w: 0.3, h: 1 },
        { at_ms: 2000, x: 0.4, y: 0, w: 0.3, h: 1 },
        { at_ms: 4000, x: 0.4, y: 0, w: 0.3, h: 1 },
      ],
      zoom: [{ at_ms: 500, scale: 1.5 }],
    };
    const fitted = fitKeyframesToClip(clip);
    expect(fitted.crop!.map((k) => k.at_ms)).toEqual([1000, 2000, 3000]);
    expect(fitted.crop![0]!.x).toBeCloseTo(cropAt(clip.crop, 1000)!.x, 4);
    expect(fitted.zoom!.map((k) => [k.at_ms, k.scale])).toEqual([
      [1000, 1.5],
      [3000, 1.5],
    ]);
    // Untouched when everything is inside.
    const inside = { ...clip, crop: [{ at_ms: 1500, x: 0, y: 0, w: 0.3, h: 1 }], zoom: undefined };
    expect(fitKeyframesToClip(inside)).toBe(inside);
  });
});
