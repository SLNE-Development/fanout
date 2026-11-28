import { describe, expect, it } from 'vitest';
import { cropPathFromSamples, motionCentre, pickFace, sampleTimes, simplify, type FrameSample } from './cropPath';
import { cropAt, cropSize } from './keyframes';

const W = 0.3164; // 9:16 window in a 16:9 frame
const base = { w: W, h: 1, inMs: 0, outMs: 10_000 };

/** Samples every 166 ms with a subject at `x(t)` plus deterministic jitter. */
function track(x: (t: number) => number | null, jitter = 0, outMs = 10_000): FrameSample[] {
  return sampleTimes(0, outMs, 6).map((t, i) => {
    const v = x(t);
    return { t, x: v === null ? null : v + jitter * Math.sin(i * 2.4), y: 0.4 };
  });
}

function check(keys: ReturnType<typeof cropPathFromSamples>, inMs = 0, outMs = 10_000) {
  expect(keys.length).toBeGreaterThanOrEqual(2);
  for (let i = 1; i < keys.length; i++) expect(keys[i]!.at_ms).toBeGreaterThanOrEqual(keys[i - 1]!.at_ms);
  for (const k of keys) {
    expect(k.at_ms).toBeGreaterThanOrEqual(inMs);
    expect(k.at_ms).toBeLessThanOrEqual(outMs);
    expect(k.w).toBe(W);
    expect(k.h).toBe(1);
    expect(k.x).toBeGreaterThanOrEqual(0);
    expect(k.x + k.w).toBeLessThanOrEqual(1 + 1e-6);
  }
}

describe('crop window size', () => {
  it('fits the target aspect into the source', () => {
    expect(cropSize(16 / 9, 9 / 16)).toEqual({ w: 0.3164, h: 1 });
    expect(cropSize(16 / 9, 1)).toEqual({ w: 0.5625, h: 1 });
    expect(cropSize(9 / 16, 1)).toEqual({ w: 1, h: 0.5625 });
    expect(cropSize(1, 1)).toEqual({ w: 1, h: 1 });
  });
});

describe('cropPathFromSamples', () => {
  it('holds still for a subject that only jitters', () => {
    const keys = cropPathFromSamples(track(() => 0.62, 0.015), base);
    check(keys);
    expect(keys).toHaveLength(2);
    expect(keys[0]!.x).toBeCloseTo(0.62 - W / 2, 2);
    expect(keys[1]!.x).toBe(keys[0]!.x);
  });

  it('pans once, eased, when the subject walks to the other side', () => {
    const keys = cropPathFromSamples(track((t) => (t < 4000 ? 0.25 : 0.75), 0.01), base);
    check(keys);
    const xs = new Set(keys.map((k) => k.x));
    expect(xs.size).toBe(2);
    const moveStart = keys.find((k, i) => i > 0 && k.x === keys[0]!.x && keys[i + 1] && keys[i + 1]!.x !== k.x)!;
    expect(moveStart.at_ms).toBeGreaterThanOrEqual(3900);
    expect(moveStart.at_ms).toBeLessThan(4600);
    // Ends on the subject and stays there.
    expect(keys[keys.length - 1]!.x).toBeCloseTo(0.75 - W / 2, 2);
    // The interpolated path never overshoots and has no jitter.
    let prev = cropAt(keys, 0)!.x;
    for (let t = 0; t <= 10_000; t += 33) {
      const x = cropAt(keys, t)!.x;
      expect(x).toBeGreaterThanOrEqual(prev - 1e-9);
      prev = x;
    }
  });

  it('ignores a short glance away', () => {
    const keys = cropPathFromSamples(track((t) => (t > 5000 && t < 5250 ? 0.9 : 0.5)), base);
    expect(new Set(keys.map((k) => k.x)).size).toBe(1);
  });

  it('jumps at scene changes instead of panning', () => {
    const keys = cropPathFromSamples(track((t) => (t < 6000 ? 0.2 : 0.8)), { ...base, cuts: [6000] });
    check(keys);
    const before = keys.filter((k) => k.at_ms < 6000);
    const after = keys.filter((k) => k.at_ms >= 6000);
    expect(before[before.length - 1]!.at_ms).toBe(5999);
    expect(after[0]!.at_ms).toBe(6000);
    expect(before.every((k) => Math.abs(k.x - (0.2 - W / 2)) < 0.02)).toBe(true);
    expect(after.every((k) => Math.abs(k.x - (0.8 - W / 2)) < 0.02)).toBe(true);
  });

  it('holds the last position over gaps and centres shots without any detection', () => {
    const keys = cropPathFromSamples(track((t) => (t < 3000 ? 0.3 : null)), base);
    expect(new Set(keys.map((k) => k.x)).size).toBe(1);
    const empty = cropPathFromSamples(
      sampleTimes(0, 10_000).map((t) => ({ t, x: null, y: null })),
      base,
    );
    expect(empty[0]!.x).toBeCloseTo(0.5 - W / 2, 3);
  });

  it('keeps the window inside the frame at the edges', () => {
    const keys = cropPathFromSamples(track(() => 0.02), base);
    expect(keys[0]!.x).toBe(0);
    const right = cropPathFromSamples(track(() => 0.99), base);
    expect(right[0]!.x).toBeCloseTo(1 - W, 4);
  });

  it('works with clip ranges that do not start at 0', () => {
    const samples = sampleTimes(20_000, 26_000).map((t) => ({ t, x: 0.5, y: 0.5 }));
    const keys = cropPathFromSamples(samples, { ...base, inMs: 20_000, outMs: 26_000 });
    check(keys, 20_000, 26_000);
    expect(keys[0]!.at_ms).toBe(20_000);
    expect(keys[keys.length - 1]!.at_ms).toBe(26_000);
  });
});

describe('helpers', () => {
  it('simplify drops the middle of holds', () => {
    const k = (at_ms: number, x: number) => ({ at_ms, x, y: 0, w: W, h: 1 });
    expect(simplify([k(0, 0.1), k(1000, 0.1), k(2000, 0.1), k(3000, 0.4)]).map((x) => x.at_ms)).toEqual([0, 2000, 3000]);
  });

  it('sampleTimes caps the number of samples', () => {
    expect(sampleTimes(0, 1000, 5)).toHaveLength(5);
    expect(sampleTimes(0, 3_600_000, 6, 900)).toHaveLength(900);
  });

  it('pickFace prefers big faces and sticks to the previous subject', () => {
    const left = { x: 0.1, y: 0.3, w: 0.1, h: 0.18, score: 0.9 };
    const right = { x: 0.7, y: 0.3, w: 0.11, h: 0.19, score: 0.9 };
    expect(pickFace([left, right], null)!.x).toBeCloseTo(0.755, 3);
    expect(pickFace([left, right], { x: 0.15, y: 0.4 })!.x).toBeCloseTo(0.15, 3);
    expect(pickFace([{ ...left, score: 0.2 }], null)).toBeNull();
  });

  it('motionCentre finds the moving area', () => {
    const w = 64;
    const h = 36;
    const a = new Uint8Array(w * h);
    const b = new Uint8Array(w * h);
    for (let y = 10; y < 20; y++) for (let x = 48; x < 56; x++) b[y * w + x] = 200;
    const c = motionCentre(a, b, w, h)!;
    expect(c.x).toBeCloseTo(52 / 64, 2);
    expect(c.y).toBeCloseTo(15 / 36, 2);
    expect(motionCentre(a, a, w, h)).toBeNull();
  });
});
