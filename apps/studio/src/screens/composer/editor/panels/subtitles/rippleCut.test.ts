import { describe, expect, it } from 'vitest';
import { newProject, timelineMs, type Project } from '../../../../../lib/project';
import { cutLength, cutRange, cutRanges, mapThroughCut } from './rippleCut';

const A = { kind: 'path', path: 'C:/a.mp4' } as const;

/** One 10 s clip with a cue, a marker, an overlay and music. */
function project(): Project {
  const p = newProject(1080, 1920, 30);
  p.video = [{ id: 'c1', source: A, in_ms: 1000, out_ms: 11_000, zoom: [{ at_ms: 1000, scale: 1 }, { at_ms: 6000, scale: 1.5 }] }];
  p.subtitles = {
    burn_in: true,
    cues: [
      { start_ms: 500, end_ms: 2500, text: 'Hallo ähm Welt', words: [{ start_ms: 500, end_ms: 900, text: 'Hallo' }, { start_ms: 1000, end_ms: 1400, text: 'ähm' }, { start_ms: 1500, end_ms: 2500, text: 'Welt' }] },
      { start_ms: 6000, end_ms: 7000, text: 'Später', words: [{ start_ms: 6000, end_ms: 7000, text: 'Später' }] },
    ],
  };
  p.markers = [
    { id: 'filler', at_ms: 1000, duration_ms: 400, kind: 'filler', label: 'ähm', origin: 'cuts' },
    { id: 'later', at_ms: 8000, kind: 'highlight' },
  ];
  p.overlays = [
    { id: 'o1', kind: 'text', start_ms: 3000, end_ms: 5000, text: { text: 'Hi' } },
    { id: 'o2', kind: 'broll', source: A, start_ms: 1200, end_ms: 4000, in_ms: 0 },
  ];
  p.audio = [
    { id: 'm1', source: A, start_ms: 0, out_ms: 9000 },
    { id: 'm2', source: A, start_ms: 6000, out_ms: 2000 },
  ];
  return p;
}

describe('ripple cut', () => {
  it('maps times through a cut', () => {
    expect(mapThroughCut(500, 1000, 1400)).toBe(500);
    expect(mapThroughCut(1200, 1000, 1400)).toBe(1000);
    expect(mapThroughCut(2000, 1000, 1400)).toBe(1600);
  });

  it('splits the clip around the cut and closes the gap', () => {
    const p = cutRange(project(), { start_ms: 1000, end_ms: 1400 });
    expect(timelineMs(p)).toBe(9600);
    expect(p.video!.map((c) => [c.in_ms, c.out_ms])).toEqual([
      [1000, 2000],
      [2400, 11_000],
    ]);
    // Ids stay unique, keyframes stay inside each piece and keep the value at the cut.
    expect(new Set(p.video!.map((c) => c.id)).size).toBe(2);
    expect(p.video![1]!.zoom!.map((k) => k.at_ms)).toEqual([2400, 6000]);
  });

  it('moves cues, words, markers, overlays and music with the cut', () => {
    const p = cutRange(project(), { start_ms: 1000, end_ms: 1400 });
    const [first, second] = p.subtitles!.cues!;
    expect(first!.text).toBe('Hallo Welt');
    expect(first!.words!.map((w) => [w.text, w.start_ms, w.end_ms])).toEqual([
      ['Hallo', 500, 900],
      ['Welt', 1100, 2100],
    ]);
    expect([second!.start_ms, second!.end_ms]).toEqual([5600, 6600]);
    // The applied suggestion is gone, later markers moved.
    expect(p.markers!.map((m) => [m.id, m.at_ms])).toEqual([['later', 7600]]);
    expect(p.overlays!.find((o) => o.id === 'o1')).toMatchObject({ start_ms: 2600, end_ms: 4600 });
    // B-roll starting inside the cut continues where the cut ends.
    expect(p.overlays!.find((o) => o.id === 'o2')).toMatchObject({ start_ms: 1000, end_ms: 3600, in_ms: 200 });
    expect(p.audio!.find((a) => a.id === 'm1')!.start_ms).toBe(0);
    expect(p.audio!.find((a) => a.id === 'm2')!.start_ms).toBe(5600);
  });

  it('applies several cuts in one step and merges overlaps', () => {
    const p = cutRanges(project(), [
      { start_ms: 6000, end_ms: 7000 },
      { start_ms: 1000, end_ms: 1400 },
      { start_ms: 1300, end_ms: 1500 },
    ]);
    expect(timelineMs(p)).toBe(10_000 - 500 - 1000);
    expect(p.subtitles!.cues!.map((c) => c.text)).toEqual(['Hallo Welt']);
    expect(p.markers!.map((m) => m.at_ms)).toEqual([6500]);
    expect(cutLength([{ start_ms: 0, end_ms: 100 }, { start_ms: 50, end_ms: 150 }, { start_ms: 300, end_ms: 400 }])).toBe(250);
  });

  it('removes a whole clip and drops slivers', () => {
    const p = newProject(1920, 1080, 30);
    p.video = [
      { id: 'a', source: A, in_ms: 0, out_ms: 1000 },
      { id: 'b', source: A, in_ms: 5000, out_ms: 6000, transition_in: { kind: 'crossfade', duration_ms: 0 } },
      { id: 'c', source: A, in_ms: 8000, out_ms: 9000 },
    ];
    const out = cutRange(p, { start_ms: 980, end_ms: 2000 });
    expect(out.video!.map((c) => [c.id, c.in_ms, c.out_ms])).toEqual([
      ['a', 0, 980],
      ['c', 8000, 9000],
    ]);
    const front = cutRange(p, { start_ms: 0, end_ms: 1010 });
    expect(front.video![0]).toMatchObject({ id: 'b', in_ms: 5010, transition_in: null });
  });

  it('ignores empty or outside ranges', () => {
    const p = project();
    expect(cutRange(p, { start_ms: 500, end_ms: 500 })).toBe(p);
    expect(cutRange(p, { start_ms: 20_000, end_ms: 30_000 })).toBe(p);
  });
});
