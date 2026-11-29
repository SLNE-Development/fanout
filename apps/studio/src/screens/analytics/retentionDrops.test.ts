import { describe, expect, it } from 'vitest';
import { biggestDrops } from './RetentionFrames';

const curve = (watch: (ratio: number) => number) => ({
  target_id: 't',
  video_id: 'v',
  duration_ms: 100_000,
  biggest_drop_at: null,
  points: Array.from({ length: 100 }, (_, i) => {
    const ratio = (i + 1) / 100;
    return { ratio, at_ms: ratio * 100_000, audience_watch_ratio: watch(ratio), relative_retention: null };
  }),
});

describe('biggestDrops', () => {
  it('ignores an even decline next to a real drop-off', () => {
    const drops = biggestDrops(curve((r) => 1 - r * 0.5 - (r >= 0.4 ? 0.2 : 0)));
    expect(drops.map((d) => d.at_ms)).toEqual([40_000]);
  });

  it('keeps several comparable drop-offs, spaced apart', () => {
    const drops = biggestDrops(curve((r) => 1 - (r >= 0.2 ? 0.1 : 0) - (r >= 0.5 ? 0.15 : 0) - (r >= 0.8 ? 0.08 : 0)));
    expect(drops.map((d) => d.at_ms)).toEqual([20_000, 50_000, 80_000]);
  });
});
