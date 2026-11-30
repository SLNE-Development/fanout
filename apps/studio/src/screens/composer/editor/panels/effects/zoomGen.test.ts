import { describe, expect, it } from 'vitest';
import type { Clip, Project } from '../../../../../lib/project';
import { newProject } from '../../../../../lib/project';
import { zoomAt } from './keyframes';
import { applyJumpCutZoom, emphasisFromCues, emphasisFromMarkers, energyPeaks, spaced, zoomKeyframes } from './zoomGen';

function sorted(keys: { at_ms: number }[]) {
  return keys.every((k, i) => i === 0 || k.at_ms > keys[i - 1]!.at_ms);
}

describe('energyPeaks', () => {
  it('finds loud moments and keeps them apart', () => {
    const hop = 50;
    const normalized = Array.from({ length: 400 }, () => 0.2); // 20 s quiet
    for (const at of [3000, 3400, 9000, 15_000]) for (let i = -2; i <= 2; i++) normalized[at / hop + i] = 0.9 - Math.abs(i) * 0.05;
    const peaks = energyPeaks({ hop_ms: hop, normalized }, 0, 20_000, { minGapMs: 2000 });
    expect(peaks.map((p) => Math.round(p.t / 100) * 100)).toEqual([3000, 9000, 15_000]);
    expect(peaks.every((p) => p.strength > 0.5 && p.strength <= 1)).toBe(true);
    // Only inside the clip range.
    expect(energyPeaks({ hop_ms: hop, normalized }, 8000, 12_000).map((p) => Math.round(p.t / 100) * 100)).toEqual([9000]);
  });

  it('returns nothing for flat audio', () => {
    expect(energyPeaks({ hop_ms: 50, normalized: Array(200).fill(0.5) }, 0, 10_000)).toEqual([]);
  });
});

describe('emphasis sources', () => {
  it('reads exclamations, caps and strong words from cues', () => {
    const e = emphasisFromCues([
      {
        start_ms: 0,
        end_ms: 2000,
        text: 'Das ist WICHTIG',
        words: [
          { start_ms: 0, end_ms: 300, text: 'Das' },
          { start_ms: 300, end_ms: 500, text: 'ist' },
          { start_ms: 500, end_ms: 1000, text: 'WICHTIG' },
        ],
      },
      { start_ms: 1100, end_ms: 1500, text: 'Wow!' },
    ]);
    expect(e.map((x) => x.t)).toEqual([500, 1100]);
  });

  it('prefers downbeats and ignores rejected markers', () => {
    const e = emphasisFromMarkers([
      { at_ms: 0, kind: 'beat', label: 'Taktanfang' },
      { at_ms: 500, kind: 'beat' },
      { at_ms: 2000, kind: 'beat', label: 'Taktanfang' },
      { at_ms: 3000, kind: 'highlight', status: 'rejected' },
      { at_ms: 4000, kind: 'highlight' },
    ]);
    expect(e.map((x) => x.t)).toEqual([0, 2000, 4000]);
  });

  it('spaced keeps the strongest of close events', () => {
    expect(spaced([{ t: 0, strength: 0.5 }, { t: 500, strength: 0.9 }, { t: 3000, strength: 0.4 }], 1000)).toEqual([
      { t: 500, strength: 0.9 },
      { t: 3000, strength: 0.4 },
    ]);
  });
});

describe('zoomKeyframes', () => {
  const events = [
    { t: 2000, strength: 1 },
    { t: 7000, strength: 0.6 },
  ];

  it('punch-in jumps on the moment and back', () => {
    const keys = zoomKeyframes(0, 10_000, events, { style: 'punch', intensity: 1 });
    expect(sorted(keys)).toBe(true);
    expect(zoomAt(keys, 1999).scale).toBe(1);
    expect(zoomAt(keys, 2000).scale).toBeCloseTo(1.3, 4);
    expect(zoomAt(keys, 3000).scale).toBeCloseTo(1.3, 4);
    expect(zoomAt(keys, 3700).scale).toBe(1);
    expect(zoomAt(keys, 7000).scale).toBeGreaterThan(1.1);
    expect(keys.every((k) => k.at_ms >= 0 && k.at_ms <= 10_000 && k.scale >= 1 && k.scale <= 5)).toBe(true);
  });

  it('gentle zoom eases in and out without jumps', () => {
    const keys = zoomKeyframes(0, 10_000, events, { style: 'gentle', intensity: 0.5 });
    expect(sorted(keys)).toBe(true);
    let prev = zoomAt(keys, 0).scale;
    let max = 0;
    for (let t = 0; t <= 10_000; t += 20) {
      const s = zoomAt(keys, t).scale;
      expect(Math.abs(s - prev)).toBeLessThan(0.01);
      prev = s;
      max = Math.max(max, s);
    }
    expect(max).toBeCloseTo(1.11, 2);
    expect(zoomAt(keys, 9900).scale).toBe(1);
  });

  it('chains close moments instead of bouncing', () => {
    const keys = zoomKeyframes(0, 10_000, [{ t: 2000, strength: 1 }, { t: 3200, strength: 1 }], { style: 'gentle', intensity: 1 });
    for (let t = 2000; t <= 3200; t += 50) expect(zoomAt(keys, t).scale).toBeGreaterThan(1.15);
  });

  it('ken burns zooms across the whole clip, alternating', () => {
    const a = zoomKeyframes(1000, 6000, [], { style: 'kenburns', intensity: 1, index: 0 });
    const b = zoomKeyframes(1000, 6000, [], { style: 'kenburns', intensity: 1, index: 1 });
    expect(a.map((k) => k.at_ms)).toEqual([1000, 6000]);
    expect(zoomAt(a, 1000).scale).toBe(1);
    expect(zoomAt(a, 6000).scale).toBeCloseTo(1.18, 4);
    expect(zoomAt(b, 1000).scale).toBeCloseTo(1.18, 4);
    expect(zoomAt(b, 6000).scale).toBe(1);
  });

  it('does nothing at intensity 0 or without moments', () => {
    expect(zoomKeyframes(0, 10_000, events, { style: 'punch', intensity: 0 })).toEqual([]);
    expect(zoomKeyframes(0, 10_000, [], { style: 'gentle', intensity: 1 })).toEqual([]);
    // Moments outside the clip are ignored.
    expect(zoomKeyframes(3000, 6000, events, { style: 'punch', intensity: 1 })).toEqual([]);
  });

  it('respects the zoom centre', () => {
    const keys = zoomKeyframes(0, 10_000, events, { style: 'punch', intensity: 1, center: { x: 0.3, y: 0.4 } });
    expect(zoomAt(keys, 2500)).toMatchObject({ cx: 0.3, cy: 0.4 });
  });
});

describe('applyJumpCutZoom', () => {
  const clip = (id: string, path: string, in_ms: number): Clip => ({ id, source: { kind: 'path', path }, in_ms, out_ms: in_ms + 2000 });
  const project = (...clips: Clip[]): Project => ({ ...newProject(1080, 1920, 30), video: clips });

  it('alternates a punch-in across jump cuts of one recording', () => {
    const { project: p, changed } = applyJumpCutZoom(project(clip('a', 'x.mp4', 0), clip('b', 'x.mp4', 3000), clip('c', 'x.mp4', 6000), clip('d', 'y.mp4', 0)), 0.5);
    expect(changed).toBe(3);
    const [a, b, c, d] = p.video!;
    expect(a!.zoom).toBeUndefined();
    expect(b!.zoom).toEqual([{ at_ms: 3000, scale: 1.2, center_x: 0.5, center_y: 0.4, easing: 'hold' }]);
    expect(c!.zoom).toBeUndefined();
    expect(d).toEqual(clip('d', 'y.mp4', 0));
  });

  it('leaves crossfades and different files alone', () => {
    const b = { ...clip('b', 'x.mp4', 3000), transition_in: { kind: 'crossfade' as const, duration_ms: 300 } };
    expect(applyJumpCutZoom(project(clip('a', 'x.mp4', 0), b), 1).changed).toBe(0);
  });
});
