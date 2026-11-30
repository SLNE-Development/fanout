/**
 * Ripple cuts: removes timeline ranges (pauses, filler words) from the video and closes the gap. Everything on
 * the timeline – overlays, music starts, markers, subtitle cues and their words – moves with the cut, so the
 * edit stays in sync. Pure functions; `cutRanges` makes one project change (one undo step).
 */
import { clipTimelineMs, type Clip, type Cue, type Project } from '../../../../../lib/project';
import { clampToTimeline, clipSpans, cloneProject, newId } from '../../ops';

export type Range = { start_ms: number; end_ms: number };

/** Pieces shorter than this (ms of timeline) are dropped instead of leaving a one-frame clip. */
export const MIN_PIECE_MS = 40;

/** Timeline time after removing [a, b): earlier stays, later moves up, inside collapses onto `a`. */
export function mapThroughCut(t: number, a: number, b: number): number {
  if (t <= a) return t;
  if (t >= b) return t - (b - a);
  return a;
}

function piece(clip: Clip, from: number, to: number, keepTransition: boolean): Clip {
  const c: Clip = { ...structuredClone(clip), in_ms: Math.round(from), out_ms: Math.round(to) };
  if (!keepTransition) c.transition_in = null;
  const keys = <K extends { at_ms: number }>(list: K[] | undefined): K[] | undefined => {
    if (!list?.length) return undefined;
    const inside = list.filter((k) => k.at_ms >= c.in_ms && k.at_ms <= c.out_ms);
    // Keep the value that was active at the new start, so the look does not jump.
    const before = [...list].reverse().find((k) => k.at_ms < c.in_ms);
    if (before && !inside.some((k) => k.at_ms === c.in_ms)) inside.unshift({ ...before, at_ms: c.in_ms });
    return inside.length ? inside : undefined;
  };
  const crop = keys(clip.crop);
  const zoom = keys(clip.zoom);
  if (crop) c.crop = crop;
  else delete c.crop;
  if (zoom) c.zoom = zoom;
  else delete c.zoom;
  return c;
}

function cutCue(c: Cue, a: number, b: number): Cue | null {
  const map = (t: number) => mapThroughCut(t, a, b);
  if (c.words?.length) {
    const words = c.words.filter((w) => !(w.start_ms >= a && w.end_ms <= b)).map((w) => ({ ...w, start_ms: map(w.start_ms), end_ms: map(w.end_ms) }));
    if (!words.length) return null;
    const start = Math.min(map(c.start_ms), words[0]!.start_ms);
    const end = Math.max(map(c.end_ms), words[words.length - 1]!.end_ms);
    const text = words.length === c.words.length ? c.text : words.map((w) => w.text).join(' ');
    return { ...c, start_ms: start, end_ms: end, text, words };
  }
  const start = map(c.start_ms);
  const end = map(c.end_ms);
  return end - start >= 1 ? { ...c, start_ms: start, end_ms: end } : null;
}

/** Removes the timeline range [start, end) with a ripple. */
export function cutRange(p: Project, range: Range): Project {
  const spans = clipSpans(p);
  const total = spans.length ? spans[spans.length - 1]!.end : 0;
  const a = Math.max(0, Math.round(range.start_ms));
  const b = Math.min(total, Math.round(range.end_ms));
  if (b - a < 1) return p;
  const next = cloneProject(p);

  // --- video
  const video: Clip[] = [];
  for (const s of spans) {
    const speed = s.clip.speed ?? 1;
    const src = (t: number) => s.clip.in_ms + (t - s.start) * speed;
    if (s.end <= a || s.start >= b) {
      video.push(structuredClone(s.clip));
      continue;
    }
    const keepLeft = a - s.start;
    const keepRight = s.end - b;
    if (keepLeft >= MIN_PIECE_MS) video.push(piece(s.clip, s.clip.in_ms, src(a), true));
    if (keepRight >= MIN_PIECE_MS) {
      const right = piece(s.clip, src(b), s.clip.out_ms, keepLeft < MIN_PIECE_MS);
      if (keepLeft >= MIN_PIECE_MS) right.id = newId('clip');
      video.push(right);
    }
  }
  if (video[0]?.transition_in) video[0] = { ...video[0], transition_in: null };
  next.video = video.filter((c) => clipTimelineMs(c) > 0);

  // --- everything else on the timeline
  const map = (t: number) => mapThroughCut(t, a, b);
  next.overlays = (next.overlays ?? []).flatMap((o) => {
    const start = map(o.start_ms);
    const end = map(o.end_ms);
    if (end - start < 1) return [];
    // A video overlay that starts inside the cut continues where the cut ends.
    const skipped = o.start_ms > a && o.start_ms < b && o.kind !== 'text' && o.kind !== 'image' ? b - o.start_ms : 0;
    return [{ ...o, start_ms: start, end_ms: end, ...(skipped ? { in_ms: (o.in_ms ?? 0) + skipped } : {}) }];
  });
  next.audio = (next.audio ?? []).map((t) => (t.start_ms > a ? { ...t, start_ms: map(t.start_ms) } : t));
  next.markers = (next.markers ?? []).flatMap((m) => {
    if (m.at_ms >= a && m.at_ms < b && (m.duration_ms ?? 0) <= b - m.at_ms) return [];
    const at = map(m.at_ms);
    const end = map(m.at_ms + (m.duration_ms ?? 0));
    return [{ ...m, at_ms: at, duration_ms: m.duration_ms ? Math.max(0, end - at) || null : m.duration_ms }];
  });
  if (next.subtitles?.cues) {
    next.subtitles = { ...next.subtitles, cues: next.subtitles.cues.flatMap((c) => cutCue(c, a, b) ?? []) };
  }
  return clampToTimeline(next);
}

/** Removes several ranges in one change (overlaps merged, applied from the end so times stay valid). */
export function cutRanges(p: Project, ranges: Range[]): Project {
  const merged: Range[] = [];
  for (const r of [...ranges].filter((r) => r.end_ms > r.start_ms).sort((x, y) => x.start_ms - y.start_ms)) {
    const last = merged[merged.length - 1];
    if (last && r.start_ms <= last.end_ms) last.end_ms = Math.max(last.end_ms, r.end_ms);
    else merged.push({ start_ms: r.start_ms, end_ms: r.end_ms });
  }
  return merged.reverse().reduce((acc, r) => cutRange(acc, r), p);
}

/** Total length removed by `ranges` (after merging overlaps). */
export function cutLength(ranges: Range[]): number {
  let total = 0;
  let end = -Infinity;
  for (const r of [...ranges].sort((x, y) => x.start_ms - y.start_ms)) {
    const s = Math.max(r.start_ms, end);
    if (r.end_ms > s) total += r.end_ms - s;
    end = Math.max(end, r.end_ms);
  }
  return total;
}
