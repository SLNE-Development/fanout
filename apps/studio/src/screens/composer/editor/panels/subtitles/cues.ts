/**
 * Cue building and editing (pure). Cues are timeline times with word timings; the ASS writer in
 * crates/transcribe groups each cue's words into lines again (`build_cues`), and `layoutCue` mirrors that so the
 * live preview shows the same line breaks as the burned-in result.
 */
import type { Cue, Word } from '../../../../../lib/project';
import { segmentWords, type TimelineWord } from './timeMap';

export type CueLimits = { maxChars: number; maxLines: number; maxGapMs?: number; maxDurationMs?: number };

/** One on-screen cue: lines of words (what the ASS writer produces for a cue). */
export type DisplayCue = { start_ms: number; end_ms: number; lines: Word[][]; cue: number };

const MAX_GAP_MS = 1200;
const MAX_DURATION_MS = 7000;
const MIN_DISPLAY_MS = 300;

const len = (s: string) => [...s].length;
const lineLen = (line: Word[]) => line.reduce((n, w) => n + len(w.text), 0) + Math.max(0, line.length - 1);

/** Words of a cue; cues without word timings get evenly spread pseudo-words. */
export function cueWords(c: Cue): Word[] {
  return segmentWords(c);
}

/** Groups words into cues; a new `group` (whisper segment), a long pause or the line limits start a new cue. */
export function buildCues(words: TimelineWord[] | Word[], limits: CueLimits): Cue[] {
  const groups: Word[][] = [];
  let current: Word[] = [];
  let group: string | undefined;
  for (const w of words) {
    const g = (w as TimelineWord).group;
    if (current.length && g !== undefined && g !== group) {
      groups.push(current);
      current = [];
    }
    group = g;
    current.push({ start_ms: w.start_ms, end_ms: w.end_ms, text: w.text });
  }
  if (current.length) groups.push(current);
  const cues: Cue[] = [];
  for (const g of groups) {
    for (const d of layoutWords(g, limits)) {
      const ws = d.flat();
      cues.push({ start_ms: ws[0]!.start_ms, end_ms: ws[ws.length - 1]!.end_ms, text: d.map((l) => l.map((w) => w.text).join(' ')).join(' '), words: ws });
    }
  }
  return finishTimes(cues);
}

/** Line/cue grouping of `build_cues` for one segment (returns cues as lines of words). */
function layoutWords(words: Word[], limits: CueLimits): Word[][][] {
  const maxChars = Math.max(1, limits.maxChars);
  const maxLines = Math.max(1, limits.maxLines);
  const maxGap = limits.maxGapMs ?? MAX_GAP_MS;
  const maxDur = limits.maxDurationMs ?? MAX_DURATION_MS;
  const out: Word[][][] = [];
  let lines: Word[][] = [];
  const flush = () => {
    if (lines.length) out.push(lines);
    lines = [];
  };
  for (const w of words) {
    const lastLine = lines[lines.length - 1];
    const last = lastLine?.[lastLine.length - 1];
    if (last && (w.start_ms - last.end_ms > maxGap || w.end_ms - lines[0]![0]!.start_ms > maxDur)) flush();
    const cur = lines[lines.length - 1];
    if (cur && lineLen(cur) + 1 + len(w.text) <= maxChars) cur.push(w);
    else if (lines.length < maxLines) lines.push([w]);
    else {
      flush();
      lines.push([w]);
    }
  }
  flush();
  return out;
}

/** Minimum display time where the next cue leaves room; never overlap (as `build_cues`). */
function finishTimes<T extends { start_ms: number; end_ms: number }>(cues: T[]): T[] {
  for (let i = 0; i < cues.length; i++) {
    const next = cues[i + 1]?.start_ms ?? Number.POSITIVE_INFINITY;
    const c = cues[i]!;
    if (c.end_ms < c.start_ms + MIN_DISPLAY_MS) c.end_ms = Math.max(c.end_ms, Math.min(c.start_ms + MIN_DISPLAY_MS, next));
    if (c.end_ms > next) c.end_ms = next;
  }
  return cues;
}

/** What the ASS writer shows for the project's cues (each cue is one segment there). */
export function layoutCues(cues: Cue[], limits: CueLimits): DisplayCue[] {
  const out: DisplayCue[] = [];
  cues.forEach((c, i) => {
    for (const lines of layoutWords(cueWords(c), limits)) {
      const first = lines[0]![0]!;
      const lastLine = lines[lines.length - 1]!;
      out.push({ start_ms: first.start_ms, end_ms: Math.max(first.start_ms, lastLine[lastLine.length - 1]!.end_ms), lines, cue: i });
    }
  });
  return finishTimes(out);
}

/** The display cue visible at `t`, if any. */
export function displayAt(list: DisplayCue[], t: number): DisplayCue | null {
  let lo = 0;
  let hi = list.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const c = list[mid]!;
    if (t < c.start_ms) hi = mid - 1;
    else if (t >= c.end_ms) lo = mid + 1;
    else return c;
  }
  return null;
}

/**
 * Index of the highlighted word inside a display cue (word highlight / pop: from its start until the next
 * word starts; the first word from the cue start) and when that highlight began.
 */
export function activeWord(d: DisplayCue, t: number): { index: number; since: number } {
  const words = d.lines.flat();
  let index = -1;
  for (let i = 0; i < words.length; i++) {
    const start = i === 0 ? d.start_ms : words[i]!.start_ms;
    if (t >= start) index = i;
  }
  return { index, since: index < 0 ? 0 : t - (index === 0 ? d.start_ms : words[index]!.start_ms) };
}

// ---------------------------------------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------------------------------------

function sortCues(cues: Cue[]): Cue[] {
  return [...cues].sort((a, b) => a.start_ms - b.start_ms);
}

/**
 * New text for a cue. With the same number of words the timings stay; otherwise the words are spread over the
 * cue's time by length.
 */
export function setCueText(c: Cue, text: string): Cue {
  const parts = text.split(/\s+/).filter(Boolean);
  const words = cueWords(c);
  if (parts.length === words.length) return { ...c, text: parts.join(' '), words: words.map((w, i) => ({ ...w, text: parts[i]! })) };
  const spread = segmentWords({ start_ms: c.start_ms, end_ms: c.end_ms, text: parts.join(' ') });
  return { ...c, text: parts.join(' '), words: spread };
}

export function updateCue(cues: Cue[], index: number, fn: (c: Cue) => Cue): Cue[] {
  return cues.map((c, i) => (i === index ? fn(c) : c));
}

/** Joins cue `index` with the next one. */
export function mergeWithNext(cues: Cue[], index: number): Cue[] {
  const a = cues[index];
  const b = cues[index + 1];
  if (!a || !b) return cues;
  const merged: Cue = { start_ms: Math.min(a.start_ms, b.start_ms), end_ms: Math.max(a.end_ms, b.end_ms), text: `${a.text} ${b.text}`.trim(), words: [...cueWords(a), ...cueWords(b)] };
  return [...cues.slice(0, index), merged, ...cues.slice(index + 2)];
}

/** Splits cue `index` before word `wordIndex` (1 … words-1). */
export function splitCue(cues: Cue[], index: number, wordIndex: number): Cue[] {
  const c = cues[index];
  if (!c) return cues;
  const words = cueWords(c);
  if (wordIndex <= 0 || wordIndex >= words.length) return cues;
  const left = words.slice(0, wordIndex);
  const right = words.slice(wordIndex);
  const at = right[0]!.start_ms;
  const a: Cue = { start_ms: c.start_ms, end_ms: Math.max(c.start_ms + 1, Math.min(at, left[left.length - 1]!.end_ms)), text: left.map((w) => w.text).join(' '), words: left };
  const b: Cue = { start_ms: Math.max(a.end_ms, at), end_ms: Math.max(c.end_ms, at + 1), text: right.map((w) => w.text).join(' '), words: right };
  return [...cues.slice(0, index), a, b, ...cues.slice(index + 1)];
}

export function removeCue(cues: Cue[], index: number): Cue[] {
  return cues.filter((_, i) => i !== index);
}

/** Moves cues (all, or those with index in `only`) by `delta` ms, never below 0. */
export function shiftCues(cues: Cue[], delta: number, only?: Set<number>): Cue[] {
  if (!delta) return cues;
  return cues.map((c, i) => {
    if (only && !only.has(i)) return c;
    const d = Math.max(delta, -c.start_ms);
    return { ...c, start_ms: c.start_ms + d, end_ms: c.end_ms + d, words: c.words?.map((w) => ({ ...w, start_ms: w.start_ms + d, end_ms: w.end_ms + d })) };
  });
}

/**
 * New start/end for a cue (dragging its edges on the timeline). Clamped to the neighbours and a minimum
 * length; word timings are scaled into the new range.
 */
export function retimeCue(cues: Cue[], index: number, start: number, end: number, minMs = 200): Cue[] {
  const c = cues[index];
  if (!c) return cues;
  const prevEnd = cues[index - 1]?.end_ms ?? 0;
  const nextStart = cues[index + 1]?.start_ms ?? Number.POSITIVE_INFINITY;
  let s = Math.max(prevEnd, Math.round(start));
  let e = Math.min(nextStart, Math.round(end));
  if (e - s < minMs) {
    if (start !== c.start_ms) s = Math.max(prevEnd, e - minMs);
    else e = Math.min(nextStart, s + minMs);
  }
  if (e <= s) return cues;
  const old = Math.max(1, c.end_ms - c.start_ms);
  const scale = (t: number) => Math.round(s + ((t - c.start_ms) / old) * (e - s));
  const words = c.words?.map((w) => ({ ...w, start_ms: scale(w.start_ms), end_ms: scale(w.end_ms) }));
  return cues.map((x, i) => (i === index ? { ...x, start_ms: s, end_ms: e, words } : x));
}

/** New timing for one word (word-level editing); keeps words in order and inside the cue. */
export function retimeWord(c: Cue, wordIndex: number, start: number, end: number): Cue {
  const words = cueWords(c).map((w) => ({ ...w }));
  const w = words[wordIndex];
  if (!w) return c;
  const lo = words[wordIndex - 1]?.end_ms ?? c.start_ms;
  const hi = words[wordIndex + 1]?.start_ms ?? c.end_ms;
  w.start_ms = Math.round(Math.min(Math.max(lo, start), hi - 1));
  w.end_ms = Math.round(Math.max(w.start_ms + 1, Math.min(hi, end)));
  return { ...c, words };
}

export type ReplaceOptions = { caseSensitive?: boolean; wholeWord?: boolean };

function pattern(find: string, opts: ReplaceOptions): RegExp {
  const escaped = find.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const body = opts.wholeWord ? `(?<![\\p{L}\\p{N}])${escaped}(?![\\p{L}\\p{N}])` : escaped;
  return new RegExp(body, opts.caseSensitive ? 'gu' : 'giu');
}

/** Indices of cues containing `find`. */
export function findCues(cues: Cue[], find: string, opts: ReplaceOptions = {}): number[] {
  if (!find) return [];
  const re = pattern(find, opts);
  return cues.flatMap((c, i) => ((re.lastIndex = 0), re.test(c.text) ? [i] : []));
}

/** Replaces every match; returns the new cues and the number of replacements. */
export function replaceInCues(cues: Cue[], find: string, replacement: string, opts: ReplaceOptions = {}): { cues: Cue[]; count: number } {
  if (!find) return { cues, count: 0 };
  const re = pattern(find, opts);
  let count = 0;
  const next = cues.map((c) => {
    const text = c.text.replace(re, () => {
      count++;
      return replacement;
    });
    return text === c.text ? c : setCueText(c, text);
  });
  return { cues: next.filter((c) => c.text.trim()), count };
}

/** Upper-case letter at the start of each cue that follows a sentence end (and at the very start). */
export function capitalizeSentences(cues: Cue[]): Cue[] {
  let sentenceStart = true;
  return cues.map((c) => {
    const words = cueWords(c).map((w) => {
      let text = w.text;
      if (sentenceStart) text = text.replace(/\p{Ll}/u, (ch) => ch.toLocaleUpperCase('de-DE'));
      sentenceStart = /[.!?…]["»“”')]*$/u.test(text);
      return { ...w, text };
    });
    return { ...c, words, text: words.map((w) => w.text).join(' ') };
  });
}

/** Removes stray spaces before punctuation and doubled spaces (whisper sometimes splits "Hallo ," ). */
export function tidySpacing(cues: Cue[]): Cue[] {
  return cues.map((c) => {
    const words: Word[] = [];
    for (const w of cueWords(c)) {
      const prev = words[words.length - 1];
      if (prev && /^[,.;:!?…%)»“]+$/u.test(w.text)) {
        words[words.length - 1] = { ...prev, text: prev.text + w.text, end_ms: Math.max(prev.end_ms, w.end_ms) };
      } else words.push({ ...w, text: w.text.trim() });
    }
    const kept = words.filter((w) => w.text);
    return { ...c, words: kept, text: kept.map((w) => w.text).join(' ') };
  });
}

/** Regroups all words into cues with new limits (after changing max characters/lines). */
export function regroupCues(cues: Cue[], limits: CueLimits): Cue[] {
  // Each old cue that ends a sentence closes a group, so sentences are not glued together.
  let group = 0;
  const words: TimelineWord[] = [];
  for (const c of sortCues(cues)) {
    for (const w of cueWords(c)) {
      words.push({ ...w, group: String(group) });
      if (/[.!?…]["»“”')]*$/u.test(w.text)) group++;
    }
  }
  return buildCues(words, limits);
}

/** Lines of text a cue shows with the given limits (for warnings in the cue list). */
export function cueLineCount(c: Cue, limits: CueLimits): { cues: number; overLong: boolean } {
  const layout = layoutWords(cueWords(c), { ...limits, maxGapMs: Number.POSITIVE_INFINITY, maxDurationMs: Number.POSITIVE_INFINITY });
  return { cues: layout.length, overLong: cueWords(c).some((w) => len(w.text) > limits.maxChars) };
}
