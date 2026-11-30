/**
 * Long → Shorts: turns a transcript plus the audio energy into highlight candidates (local AI `highlights`)
 * and builds a 9:16 project for one of them.
 */
import type { EnergyEnvelope, Highlight, HighlightSegment, SceneChange, TimedText, Transcript } from '../../../lib/engine';
import { localAi, type Trust } from '../../../lib/engine';
import type { Cue, MediaSource, Project, SubtitleStyle } from '../../../lib/project';
import { newProject } from '../../../lib/project';
import { newId } from '../editor/ops';
import { fallbackStyle } from '../editor/panels/subtitles/auto';
import { integrations } from './integrations';

export const SHORT_W = 1080;
export const SHORT_H = 1920;
/** The AI crate caps its input; long videos are sent in parts of about this many characters. */
const CHUNK_CHARS = 9_000;

/** Mean of the normalised energy envelope between two times (0..1). */
export function energyBetween(env: EnergyEnvelope | null, start: number, end: number): number {
  if (!env || env.normalized.length === 0 || env.hop_ms <= 0) return 0.5;
  const a = Math.max(0, Math.floor(start / env.hop_ms));
  const b = Math.min(env.normalized.length, Math.max(a + 1, Math.ceil(end / env.hop_ms)));
  let sum = 0;
  for (let i = a; i < b; i++) sum += env.normalized[i] ?? 0;
  return b > a ? sum / (b - a) : 0.5;
}

/**
 * Segments for the highlight prompt: transcript segments with an energy value that mixes loudness (80 %) and
 * how many cuts happen there (20 %, lively edits).
 */
export function highlightSegments(segments: TimedText[], energy: EnergyEnvelope | null, scenes: SceneChange[]): HighlightSegment[] {
  return segments.map((s) => {
    const len = Math.max(1, s.end_ms - s.start_ms);
    const cuts = scenes.filter((c) => c.at_ms >= s.start_ms && c.at_ms < s.end_ms).length;
    const cutRate = Math.min(1, (cuts * 10_000) / len / 3);
    const e = 0.8 * energyBetween(energy, s.start_ms, s.end_ms) + 0.2 * cutRate;
    return { ...s, energy: Math.round(e * 1000) / 1000 };
  });
}

/** Splits segments into parts the AI can take in one request (overlapping by one segment). */
export function chunkSegments<T extends TimedText>(segments: T[], maxChars = CHUNK_CHARS): T[][] {
  const out: T[][] = [];
  let cur: T[] = [];
  let chars = 0;
  for (const s of segments) {
    if (chars + s.text.length > maxChars && cur.length > 0) {
      out.push(cur);
      cur = [cur[cur.length - 1]!];
      chars = cur[0]!.text.length;
    }
    cur.push(s);
    chars += s.text.length;
  }
  if (cur.length) out.push(cur);
  return out;
}

/** Ranked, non-overlapping highlights over all parts. */
export function mergeHighlights(lists: Highlight[][], count: number): Highlight[] {
  const all = lists.flat().sort((a, b) => b.score - a.score);
  const out: Highlight[] = [];
  for (const h of all) {
    if (out.every((o) => h.end_ms <= o.start_ms || h.start_ms >= o.end_ms)) out.push(h);
    if (out.length >= count) break;
  }
  return out;
}

export async function findHighlights(segments: HighlightSegment[], opts: { count: number; min_ms: number; max_ms: number }, onPart?: (done: number, total: number) => void): Promise<Highlight[]> {
  const parts = chunkSegments(segments);
  const lists: Highlight[][] = [];
  for (let i = 0; i < parts.length; i++) {
    onPart?.(i, parts.length);
    lists.push(await localAi.highlights(parts[i]!, { count: Math.max(3, Math.ceil((opts.count * 1.5) / parts.length)), min_ms: opts.min_ms, max_ms: opts.max_ms }));
  }
  onPart?.(parts.length, parts.length);
  return mergeHighlights(lists, opts.count);
}

/** Static centre crop of a source for a target aspect ratio (normalised crop window). */
export function centerCrop(srcW: number, srcH: number, dstW: number, dstH: number): { x: number; y: number; w: number; h: number } {
  const src = srcW / srcH;
  const dst = dstW / dstH;
  if (Math.abs(src - dst) < 0.01) return { x: 0, y: 0, w: 1, h: 1 };
  if (src > dst) {
    const w = dst / src;
    return { x: (1 - w) / 2, y: 0, w, h: 1 };
  }
  const h = src / dst;
  return { x: 0, y: (1 - h) / 2, w: 1, h };
}

/** Subtitle cues of a source range, shifted to the clip (word timings kept). */
export function cuesForRange(t: Transcript | null, start: number, end: number): Cue[] {
  if (!t) return [];
  const cues: Cue[] = [];
  for (const s of t.segments) {
    if (s.end_ms <= start || s.start_ms >= end) continue;
    const words = s.words
      .filter((w) => w.end_ms > start && w.start_ms < end)
      .map((w) => ({ start_ms: Math.max(0, w.start_ms - start), end_ms: Math.min(end - start, w.end_ms - start), text: w.text.trim() }))
      .filter((w) => w.text && w.end_ms > w.start_ms);
    const text = words.length ? words.map((w) => w.text).join(' ') : s.text.trim();
    if (!text) continue;
    cues.push({ start_ms: Math.max(0, s.start_ms - start), end_ms: Math.min(end - start, s.end_ms - start), text, words: words.length ? words : undefined });
  }
  return cues.filter((c) => c.end_ms > c.start_ms);
}

export type ShortBuild = { project: Project; reframed: 'auto' | 'center' | 'none'; subtitles: 'burned' | 'none' };

/**
 * Project for one highlight: 9:16 canvas, the clip range, reframing (auto-reframe following the subject, a
 * centre crop when tracking fails) and the transcript as subtitles, burned in with the channel's style.
 */
export async function buildShortProject(opts: {
  source: MediaSource;
  srcW: number | null;
  srcH: number | null;
  fps: number | null;
  highlight: Pick<Highlight, 'start_ms' | 'end_ms'>;
  transcript: Transcript | null;
  channelIds: string[];
  trust: Trust;
}): Promise<ShortBuild> {
  const { start_ms: start, end_ms: end } = opts.highlight;
  const p = newProject(SHORT_W, SHORT_H, Math.round((opts.fps ?? 30) * 100) / 100 || 30);
  p.video = [{ id: newId('clip'), source: opts.source, in_ms: start, out_ms: end }];
  let reframed: ShortBuild['reframed'] = 'none';
  if (opts.srcW && opts.srcH && Math.abs(opts.srcW / opts.srcH - SHORT_W / SHORT_H) > 0.01) {
    const c = centerCrop(opts.srcW, opts.srcH, SHORT_W, SHORT_H);
    p.video[0]!.crop = [{ at_ms: start, ...c }];
    reframed = 'center';
  }
  const hooks = integrations();
  let project: Project = p;
  if (reframed !== 'none') {
    try {
      project = await hooks.autoReframe(p, { width: SHORT_W, height: SHORT_H, trust: opts.trust });
      reframed = 'auto';
    } catch {
      // Tracking failed (e.g. the video cannot be decoded in the WebView): keep the centre crop.
      project = p;
    }
  }
  const cues = cuesForRange(opts.transcript, start, end);
  let subtitles: ShortBuild['subtitles'] = 'none';
  if (cues.length) {
    let style: SubtitleStyle | null | undefined = null;
    try {
      style = await hooks.defaultSubtitleStyle(opts.channelIds);
    } catch {
      style = null;
    }
    // Shorts are watched muted: burned in, in the channel's style or the shipped vertical look.
    project = { ...project, subtitles: { cues, style: style ?? fallbackStyle(project.canvas), burn_in: true } };
    subtitles = 'burned';
  }
  project.markers = [{ id: newId('marker'), at_ms: 0, kind: 'highlight', duration_ms: end - start, label: 'Short aus langem Video', origin: 'ai', status: 'accepted' }];
  return { project, reframed, subtitles };
}

/** Title for the new draft: the hook, short enough for YouTube. */
export function shortTitle(hook: string, fallback: string): string {
  const t = (hook || fallback).replace(/\s+/g, ' ').trim();
  return t.length <= 100 ? t : `${t.slice(0, 97).trimEnd()}…`;
}
