/**
 * Source ↔ timeline time mapping for subtitles. Transcripts are made from the source files (source times);
 * the project's cues live on the edited timeline, so trims, splits, reordering and speed changes are applied
 * by mapping every word through the clip that shows it. Pure functions, no React.
 */
import type { Clip, MediaSource, Project, Word } from '../../../../../lib/project';
import { clipSpans, sameSource, sourceKey, spanAt, type ClipSpan } from '../../ops';

export type SourceWord = { start_ms: number; end_ms: number; text: string };
export type SourceSegment = { start_ms: number; end_ms: number; text: string; words: SourceWord[] };

/** Timeline word plus the segment it came from (cue boundaries follow the speaker's sentences). */
export type TimelineWord = Word & { group: string };

/** Source position under a timeline time (the later clip wins inside a crossfade). */
export function timelineToSource(p: Project, t: number): { index: number; source: MediaSource; source_ms: number } | null {
  const span = spanAt(p, t);
  if (!span) return null;
  const speed = span.clip.speed ?? 1;
  const ms = Math.min(span.clip.out_ms, span.clip.in_ms + (t - span.start) * speed);
  return { index: span.index, source: span.clip.source, source_ms: ms };
}

/** Every timeline time that shows source time `ms` of `source` (a file can be used by several clips). */
export function sourceToTimeline(p: Project, source: MediaSource, ms: number): number[] {
  const out: number[] = [];
  for (const s of clipSpans(p)) {
    if (!sameSource(s.clip.source, source) || ms < s.clip.in_ms || ms > s.clip.out_ms) continue;
    out.push(s.start + (ms - s.clip.in_ms) / (s.clip.speed ?? 1));
  }
  return out;
}

function mapIn(span: ClipSpan, ms: number): number {
  return span.start + (ms - span.clip.in_ms) / (span.clip.speed ?? 1);
}

/** Segments without word timestamps get evenly spread pseudo-words (same rule as crates/transcribe). */
export function segmentWords(seg: { start_ms: number; end_ms: number; text: string; words?: SourceWord[] }): SourceWord[] {
  if (seg.words?.length) return seg.words;
  const parts = seg.text.split(/\s+/).filter(Boolean);
  if (!parts.length) return [];
  const total = Math.max(1, parts.reduce((n, w) => n + [...w].length, 0));
  const dur = Math.max(0, seg.end_ms - seg.start_ms);
  let t = seg.start_ms;
  let acc = 0;
  return parts.map((text) => {
    acc += [...text].length;
    const end = seg.start_ms + Math.floor((dur * acc) / total);
    const w = { start_ms: t, end_ms: end, text };
    t = end;
    return w;
  });
}

/**
 * Maps source transcripts (by `sourceKey`) onto the timeline. A word is kept when its middle lies inside a
 * clip's range; it is clamped to the clip and scaled by the clip's speed. Words that a following clip covers
 * (crossfade) are dropped. Result is sorted by time.
 */
export function mapTranscriptsToTimeline(p: Project, transcripts: Record<string, SourceSegment[]>): TimelineWord[] {
  const spans = clipSpans(p);
  const out: TimelineWord[] = [];
  spans.forEach((span, si) => {
    const segments = transcripts[sourceKey(span.clip.source)];
    if (!segments) return;
    const limit = spans[si + 1]?.start ?? Number.POSITIVE_INFINITY;
    segments.forEach((seg, gi) => {
      for (const w of segmentWords(seg)) {
        if (!inClip(span.clip, w)) continue;
        const start = Math.round(mapIn(span, Math.max(w.start_ms, span.clip.in_ms)));
        const end = Math.round(mapIn(span, Math.min(Math.max(w.end_ms, w.start_ms), span.clip.out_ms)));
        if (start >= limit) continue;
        out.push({ start_ms: start, end_ms: Math.max(start, Math.min(end, limit)), text: w.text.trim(), group: `${si}:${gi}` });
      }
    });
  });
  return out.filter((w) => w.text).sort((a, b) => a.start_ms - b.start_ms || a.end_ms - b.end_ms);
}

function inClip(clip: Clip, w: SourceWord): boolean {
  const mid = (w.start_ms + Math.max(w.start_ms, w.end_ms)) / 2;
  return mid >= clip.in_ms && mid <= clip.out_ms;
}

/** Distinct sources of the main video track (what is transcribed). */
export function spokenSources(p: Project): MediaSource[] {
  const seen = new Set<string>();
  const out: MediaSource[] = [];
  for (const c of p.video ?? []) {
    const k = sourceKey(c.source);
    if (!seen.has(k)) {
      seen.add(k);
      out.push(c.source);
    }
  }
  return out;
}

/**
 * Silences of the sources (source times) as timeline intervals, clipped to what each clip shows and merged.
 */
export function silencesOnTimeline(p: Project, silencesFor: (s: MediaSource) => { start_ms: number; end_ms: number }[] | null): { start_ms: number; end_ms: number }[] {
  const out: { start_ms: number; end_ms: number }[] = [];
  for (const span of clipSpans(p)) {
    for (const iv of silencesFor(span.clip.source) ?? []) {
      const a = Math.max(iv.start_ms, span.clip.in_ms);
      const b = Math.min(iv.end_ms, span.clip.out_ms);
      if (b <= a) continue;
      out.push({ start_ms: Math.round(mapIn(span, a)), end_ms: Math.round(mapIn(span, b)) });
    }
  }
  return mergeIntervals(out);
}

export function mergeIntervals<T extends { start_ms: number; end_ms: number }>(list: T[]): { start_ms: number; end_ms: number }[] {
  const sorted = [...list].sort((a, b) => a.start_ms - b.start_ms);
  const out: { start_ms: number; end_ms: number }[] = [];
  for (const iv of sorted) {
    const last = out[out.length - 1];
    if (last && iv.start_ms <= last.end_ms) last.end_ms = Math.max(last.end_ms, iv.end_ms);
    else out.push({ start_ms: iv.start_ms, end_ms: iv.end_ms });
  }
  return out;
}
