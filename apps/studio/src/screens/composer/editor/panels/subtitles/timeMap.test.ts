import { describe, expect, it } from 'vitest';
import { newProject, type Clip, type Project } from '../../../../../lib/project';
import { mapTranscriptsToTimeline, mergeIntervals, silencesOnTimeline, sourceToTimeline, timelineToSource } from './timeMap';

const A = { kind: 'path', path: 'C:/a.mp4' } as const;
const B = { kind: 'path', path: 'C:/b.mp4' } as const;

function project(clips: Clip[]): Project {
  const p = newProject(1080, 1920, 30);
  p.video = clips;
  return p;
}

describe('timeline ↔ source mapping', () => {
  // A[1000..3000] (2 s), A[5000..6000] at 2× (0.5 s), B[0..1000] (1 s) → timeline 0..3500
  const p = project([
    { source: A, in_ms: 1000, out_ms: 3000 },
    { source: A, in_ms: 5000, out_ms: 6000, speed: 2 },
    { source: B, in_ms: 0, out_ms: 1000 },
  ]);

  it('maps timeline times into the clip under them', () => {
    expect(timelineToSource(p, 0)).toEqual({ index: 0, source: A, source_ms: 1000 });
    expect(timelineToSource(p, 1500)).toEqual({ index: 0, source: A, source_ms: 2500 });
    expect(timelineToSource(p, 2250)).toEqual({ index: 1, source: A, source_ms: 5500 });
    expect(timelineToSource(p, 3000)).toEqual({ index: 2, source: B, source_ms: 500 });
    expect(timelineToSource(p, 9999)).toBeNull();
  });

  it('finds every timeline position of a source time', () => {
    expect(sourceToTimeline(p, A, 2000)).toEqual([1000]);
    expect(sourceToTimeline(p, A, 5500)).toEqual([2250]);
    expect(sourceToTimeline(p, A, 4000)).toEqual([]); // cut out
    expect(sourceToTimeline(p, B, 1000)).toEqual([3500]);
  });

  it('maps transcript words through trims, splits and speed and drops cut words', () => {
    const words = mapTranscriptsToTimeline(p, {
      'path:C:/a.mp4': [
        {
          start_ms: 0,
          end_ms: 6000,
          text: '',
          words: [
            { start_ms: 200, end_ms: 600, text: 'weg' }, // before the first clip
            { start_ms: 1100, end_ms: 1500, text: 'Hallo' },
            { start_ms: 2800, end_ms: 3300, text: 'Rand' }, // middle (3050) is outside → dropped
            { start_ms: 4000, end_ms: 4500, text: 'raus' }, // removed part
            { start_ms: 5200, end_ms: 5600, text: 'schnell' },
          ],
        },
      ],
      'path:C:/b.mp4': [{ start_ms: 100, end_ms: 900, text: 'Ende gute', words: [] }],
    });
    expect(words.map((w) => [w.text, w.start_ms, w.end_ms])).toEqual([
      ['Hallo', 100, 500],
      ['schnell', 2100, 2300],
      ['Ende', 2600, 3000],
      ['gute', 3000, 3400],
    ]);
    // Words of different clips are different groups (cues never span a cut).
    expect(new Set(words.map((w) => w.group)).size).toBe(3);
  });

  it('follows reordered clips', () => {
    const swapped = project([
      { source: B, in_ms: 0, out_ms: 1000 },
      { source: A, in_ms: 1000, out_ms: 3000 },
    ]);
    const words = mapTranscriptsToTimeline(swapped, {
      'path:C:/a.mp4': [{ start_ms: 1000, end_ms: 2000, text: 'eins', words: [{ start_ms: 1000, end_ms: 1400, text: 'eins' }] }],
      'path:C:/b.mp4': [{ start_ms: 0, end_ms: 500, text: 'null', words: [{ start_ms: 0, end_ms: 500, text: 'null' }] }],
    });
    expect(words.map((w) => [w.text, w.start_ms])).toEqual([
      ['null', 0],
      ['eins', 1000],
    ]);
  });

  it('maps source silences onto the timeline and merges them', () => {
    const silences = silencesOnTimeline(p, (s) => (s.kind === 'path' && s.path === A.path ? [{ start_ms: 2500, end_ms: 5200 }] : [{ start_ms: 0, end_ms: 200 }]));
    // A: 2500..3000 → 1500..2000, 5000..5200 at 2× → 2000..2100 (touching → merged); B: 0..200 → 2500..2700
    expect(silences).toEqual([
      { start_ms: 1500, end_ms: 2100 },
      { start_ms: 2500, end_ms: 2700 },
    ]);
    expect(mergeIntervals([{ start_ms: 5, end_ms: 9 }, { start_ms: 0, end_ms: 6 }])).toEqual([{ start_ms: 0, end_ms: 9 }]);
  });
});
