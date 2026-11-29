import { describe, expect, it } from 'vitest';
import type { Clip } from '../../../../lib/project';
import {
  beatCut,
  beatMarkers,
  cutGrid,
  cutTimes,
  energyOrder,
  keepSourceOrder,
  pickSegments,
  placeGrid,
  sharpnessFactor,
  soundDesignMarkers,
  type TimelineGrid,
} from './beatSync';

/** 120 BPM: a beat every 500 ms, a bar every 2 s. */
function grid(bars: number, sections: TimelineGrid['sections'] = []): TimelineGrid {
  const beats = Array.from({ length: bars * 4 }, (_, i) => i * 500);
  return { beats, bars: beats.filter((_, i) => i % 4 === 0), sections };
}

const clip = (in_ms: number, out_ms: number, extra: Partial<Clip> = {}): Clip => ({ source: { kind: 'path', path: 'a.mp4' }, in_ms, out_ms, ...extra });

describe('placeGrid', () => {
  it('offsets file times by the track position and drops what the track does not play', () => {
    const g = placeGrid({ beats_ms: [0, 500, 1000, 1500, 2000, 2500], bars_ms: [0, 2000], sections: [{ kind: 'drop', start_ms: 0, end_ms: 4000 }] }, { start_ms: 1000, in_ms: 500, out_ms: 2000 });
    expect(g.beats).toEqual([1000, 1500, 2000, 2500]);
    expect(g.bars).toEqual([2500]);
    expect(g.sections).toEqual([{ kind: 'drop', start_ms: 1000, end_ms: 2500 }]);
  });

  it('accepts analysis results with downbeats', () => {
    expect(placeGrid({ beats_ms: [0, 400], downbeats_ms: [0] }, { start_ms: 0, out_ms: 1000 }).bars).toEqual([0]);
  });
});

describe('cutGrid', () => {
  it('supports beats, two beats and bars', () => {
    const g = grid(2);
    expect(cutGrid(g, 'beat')).toHaveLength(8);
    expect(cutGrid(g, 'two_beats')).toEqual([0, 1000, 2000, 3000]);
    expect(cutGrid(g, 'bar')).toEqual([0, 2000]);
  });

  it('cuts faster in drops when matching energy', () => {
    const g = grid(4, [
      { kind: 'intro', start_ms: 0, end_ms: 4000 },
      { kind: 'drop_2', start_ms: 4000, end_ms: 8000 },
    ]);
    expect(cutGrid(g, 'energy')).toEqual([0, 2000, 4000, 5000, 6000, 7000]);
  });

  it('keeps the two-beat phase on the downbeats', () => {
    const g: TimelineGrid = { beats: [250, 750, 1250, 1750, 2250], bars: [750], sections: [] };
    expect(cutGrid(g, 'two_beats')).toEqual([750, 1750]);
  });
});

describe('beatCut', () => {
  it('snaps every cut to the nearest bar without inventing source material', () => {
    const clips = [clip(0, 2300), clip(1000, 2900), clip(0, 3000)];
    const facts = [{ sourceDuration: 10_000 }, { sourceDuration: 10_000 }, { sourceDuration: 10_000 }];
    const r = beatCut(clips, facts, grid(8), { unit: 'bar', order: 'keep' });
    expect(r.cuts).toEqual([2000, 4000]);
    expect(r.clips.map((c) => c.out_ms - c.in_ms)).toEqual([2000, 2000, 2000]);
    expect(r.clips[1]!.in_ms).toBe(1000);
  });

  it('only shortens a clip whose source length is unknown', () => {
    const r = beatCut([clip(0, 1900), clip(0, 1000)], [{ sourceDuration: null }, { sourceDuration: null }], grid(4), { unit: 'bar', order: 'keep' });
    // 1900 cannot grow to 2000 → no bar in reach; falls back to two beats? No – unit is bar, so it stays.
    expect(r.clips[0]!.out_ms).toBe(1900);
    const beats = beatCut([clip(0, 1900), clip(0, 1000)], [{ sourceDuration: null }, { sourceDuration: null }], grid(4), { unit: 'beat', order: 'keep' });
    expect(beats.cuts).toEqual([1500]);
  });

  it('respects speed when computing source out-points', () => {
    const r = beatCut([clip(0, 4400, { speed: 2 }), clip(0, 1000)], [{ sourceDuration: 20_000 }, { sourceDuration: 20_000 }], grid(4), { unit: 'bar', order: 'keep' });
    expect(r.cuts).toEqual([2000]);
    expect(r.clips[0]!.out_ms).toBe(4000);
  });

  it('ends exactly at the end of the music and drops what does not fit', () => {
    const clips = [clip(0, 3000), clip(0, 3000), clip(0, 3000), clip(0, 3000)];
    const facts = clips.map(() => ({ sourceDuration: 10_000 }));
    const r = beatCut(clips, facts, grid(8), { unit: 'bar', order: 'keep', endMs: 7000 });
    const total = r.clips.reduce((s, c) => s + (c.out_ms - c.in_ms), 0);
    expect(total).toBe(7000);
    expect(r.dropped).toBeGreaterThan(0);
  });

  it('aligns the best moment with the cut in energy mode', () => {
    const facts = [{ sourceDuration: 20_000, moments: [{ start_ms: 9000, end_ms: 11_000, score: 0.9 }, { start_ms: 1000, end_ms: 2000, score: 0.2 }] }];
    const r = beatCut([clip(0, 2000)], facts, grid(4), { unit: 'energy', order: 'keep' });
    expect(r.clips[0]!.in_ms).toBe(9000 - 400);
  });

  it('puts the most energetic clips into the drop', () => {
    const g = grid(4, [
      { kind: 'intro', start_ms: 0, end_ms: 4000 },
      { kind: 'drop', start_ms: 4000, end_ms: 8000 },
    ]);
    const clips = [clip(0, 4000), clip(0, 4000)];
    const order = energyOrder(clips, [{ sourceDuration: null, energy: 0.9 }, { sourceDuration: null, energy: 0.1 }], g);
    expect(order).toEqual([1, 0]);
  });

  it('keeps the segments of one source in their original order', () => {
    const src = (path: string, inMs: number): Clip => ({ ...clip(inMs, inMs + 1000), source: { kind: 'path', path } });
    // speech.mp4 twice (0 s and 5 s), broll.mp4 once; energy put the later speech part first.
    const clips = [src('speech.mp4', 0), src('speech.mp4', 5000), src('broll.mp4', 0)];
    expect(keepSourceOrder([1, 2, 0], clips)).toEqual([0, 2, 1]);
    expect(keepSourceOrder([2, 0, 1], clips)).toEqual([2, 0, 1]);
  });
});

describe('pickSegments', () => {
  it('takes the best moment of every clip first and avoids duplicates', () => {
    const segs = pickSegments(
      [
        { clip: 0, durationMs: 20_000, moments: [{ start_ms: 1000, end_ms: 4000, score: 0.9 }, { start_ms: 1500, end_ms: 4500, score: 0.85 }, { start_ms: 12_000, end_ms: 15_000, score: 0.5 }] },
        { clip: 1, durationMs: 10_000, moments: [{ start_ms: 5000, end_ms: 8000, score: 0.4 }] },
      ],
      { targetMs: 9000, minMs: 1000, maxMs: 3000 },
    );
    expect(segs.map((s) => [s.clip, s.in_ms])).toEqual([
      [0, 1000],
      [0, 12_000],
      [1, 5000],
    ]);
  });

  it('penalises blurry moments and falls back to the middle without analysis', () => {
    const segs = pickSegments(
      [
        { clip: 0, durationMs: 10_000, moments: [{ start_ms: 0, end_ms: 2000, score: 0.9 }, { start_ms: 5000, end_ms: 7000, score: 0.6 }], sharpness: [20, 400] },
        { clip: 1, durationMs: 6000, moments: [] },
      ],
      { targetMs: 3000, minMs: 1000, maxMs: 2000, order: 'score' },
    );
    expect(segs[0]).toMatchObject({ clip: 0, in_ms: 5000 });
    expect(segs[1]).toMatchObject({ clip: 1, in_ms: 2000, out_ms: 4000 });
    expect(sharpnessFactor(null)).toBe(0.8);
    expect(sharpnessFactor(1000)).toBe(1);
  });

  it('skips clips that are too short', () => {
    expect(pickSegments([{ clip: 0, durationMs: 200, moments: [] }], { targetMs: 5000 })).toEqual([]);
  });
});

describe('markers and sound design', () => {
  it('emphasises downbeats', () => {
    const m = beatMarkers(grid(2), 3000);
    expect(m).toHaveLength(7);
    expect(m[0]).toMatchObject({ kind: 'beat', score: 1, label: 'Takt 1' });
    expect(m[1]!.score).toBeLessThan(1);
    expect(m[4]).toMatchObject({ label: 'Takt 2' });
  });

  it('computes cut times with crossfades', () => {
    expect(cutTimes([clip(0, 1000), clip(0, 1000), clip(0, 1000, { transition_in: { kind: 'crossfade', duration_ms: 200 } })])).toEqual([1000, 1800]);
  });

  it('places effects at cuts and text, thins out at low intensity and adds a riser to the drop', () => {
    const cuts = [1000, 1100, 3000, 5000];
    const full = soundDesignMarkers(cuts, [{ kind: 'text', start_ms: 4000 }, { kind: 'image', start_ms: 4500 }], 8000, { cut: 'whoosh', text: 'impact', riserToDrop: true, intensity: 0.8 }, 5000);
    expect(full.map((m) => `${m.kind}@${m.at_ms}`)).toEqual(['whoosh@1000', 'whoosh@3000', 'impact@4000', 'whoosh@5000', 'riser@5000']);
    const sparse = soundDesignMarkers(cuts, [], 8000, { cut: 'whoosh', text: null, riserToDrop: false, intensity: 0.2 });
    expect(sparse.map((m) => m.at_ms)).toEqual([1000, 3000]);
    expect(sparse[0]!.gain_db).toBeLessThan(full[0]!.gain_db);
  });
});
