import { describe, expect, it } from 'vitest';
import type { Post } from '../../lib/hub';
import { layout } from '../Calendar';

const monday = new Date(2026, 10, 30);
const post = (id: string, hour: number, minute = 0) =>
  ({ id, title: id, status: 'scheduled', scheduled_at: new Date(2026, 11, 1, hour, minute).toISOString(), targets: [] }) as unknown as Post;

describe('week layout', () => {
  it('puts two overlapping posts side by side', () => {
    const { placed, overflow } = layout([post('a', 10), post('b', 10, 15)], monday);
    expect(overflow).toEqual([]);
    expect(placed.map((p) => [p.col, p.cols, !!p.hidden])).toEqual([
      [0, 2, false],
      [1, 2, false],
    ]);
  });

  it('collapses more than two overlapping posts into a "+N" chip', () => {
    const { placed, overflow } = layout([post('a', 10), post('b', 10), post('c', 10, 15), post('d', 10, 30)], monday);
    expect(placed.filter((p) => !p.hidden).map((p) => p.post.id)).toEqual(['a']);
    expect(overflow).toHaveLength(1);
    expect(overflow[0]!.posts.map((p) => p.post.id).sort()).toEqual(['b', 'c', 'd']);
    expect(overflow[0]!.day).toBe(1);
  });
});
