/**
 * Pure timeline operations on a Project (no React). Every function returns a new project and never mutates
 * its input. Timeline times are milliseconds on the main timeline (after speed and crossfades); clip
 * `in_ms`/`out_ms` are source times (see lib/project.ts).
 */
import { clipTimelineMs, MAX_SPEED, MIN_SPEED, timelineMs, type AudioTrack, type Clip, type MediaSource, type Overlay, type Project } from '../../../lib/project';
import { fitKeyframesToClip } from './panels/effects/keyframes';

/** Shortest clip the editor allows (ms of timeline). */
export const MIN_CLIP_MS = 100;

export function newId(prefix = 'id'): string {
  return `${prefix}_${crypto.randomUUID().slice(0, 8)}`;
}

/** Deep copy (projects are plain JSON). */
export function cloneProject(p: Project): Project {
  return structuredClone(p);
}

/** Gives every clip, overlay, audio track and marker an id (older projects may lack them). */
export function ensureIds(p: Project): Project {
  const needs =
    (p.video ?? []).some((c) => !c.id) || (p.overlays ?? []).some((o) => !o.id) || (p.audio ?? []).some((a) => !a.id) || (p.markers ?? []).some((m) => !m.id);
  if (!needs) return p;
  const next = cloneProject(p);
  next.video = (next.video ?? []).map((c) => (c.id ? c : { ...c, id: newId('clip') }));
  next.overlays = (next.overlays ?? []).map((o) => (o.id ? o : { ...o, id: newId('ovl') }));
  next.audio = (next.audio ?? []).map((a) => (a.id ? a : { ...a, id: newId('aud') }));
  next.markers = (next.markers ?? []).map((m) => (m.id ? m : { ...m, id: newId('mrk') }));
  return next;
}

export type ClipSpan = { index: number; clip: Clip; start: number; end: number };

/** Timeline position of every clip (crossfades overlap the previous clip). */
export function clipSpans(p: Project): ClipSpan[] {
  const spans: ClipSpan[] = [];
  let total = 0;
  (p.video ?? []).forEach((clip, index) => {
    const len = clipTimelineMs(clip);
    const t = clip.transition_in;
    const overlap = index > 0 && t?.kind === 'crossfade' ? Math.min(t.duration_ms ?? 0, len) : 0;
    const start = Math.max(0, total - overlap);
    spans.push({ index, clip, start, end: start + len });
    total = start + len;
  });
  return spans;
}

/** The clip under timeline time `t` (the later clip wins inside a crossfade). */
export function spanAt(p: Project, t: number): ClipSpan | null {
  const spans = clipSpans(p);
  for (let i = spans.length - 1; i >= 0; i--) {
    const s = spans[i]!;
    if (t >= s.start && t < s.end) return s;
  }
  const last = spans[spans.length - 1];
  return last && t >= last.end && t <= last.end + 1 ? last : null;
}

/** Source time inside `clip` for an offset from the clip's timeline start. */
export function sourceTime(clip: Clip, offsetMs: number): number {
  return clip.in_ms + offsetMs * (clip.speed ?? 1);
}

/** Timeline time of a source time inside the clip at `span` (null if outside the clip's range). */
export function timelineTimeOf(span: ClipSpan, sourceMs: number): number | null {
  if (sourceMs < span.clip.in_ms || sourceMs > span.clip.out_ms) return null;
  return span.start + (sourceMs - span.clip.in_ms) / (span.clip.speed ?? 1);
}

export function sameSource(a: MediaSource, b: MediaSource): boolean {
  if (a.kind !== b.kind) return false;
  return a.kind === 'path' ? a.path === (b as { path: string }).path : a.id === (b as { id: string }).id;
}

export function sourceKey(s: MediaSource): string {
  return s.kind === 'path' ? `path:${s.path}` : `${s.kind}:${s.id}`;
}

/** Shifts overlays, audio tracks, markers and subtitle cues that start at or after `at` by `delta` ms. */
export function ripple(p: Project, at: number, delta: number): Project {
  if (delta === 0) return p;
  const shift = (t: number) => (t >= at ? Math.max(0, t + delta) : t);
  const next = cloneProject(p);
  next.overlays = (next.overlays ?? []).map((o: Overlay) => (o.start_ms >= at ? { ...o, start_ms: shift(o.start_ms), end_ms: Math.max(shift(o.start_ms) + 1, shift(o.end_ms)) } : o));
  next.audio = (next.audio ?? []).map((a: AudioTrack) => (a.start_ms >= at ? { ...a, start_ms: shift(a.start_ms) } : a));
  next.markers = (next.markers ?? []).map((m) => (m.at_ms >= at ? { ...m, at_ms: shift(m.at_ms) } : m));
  if (next.subtitles?.cues) {
    next.subtitles = {
      ...next.subtitles,
      cues: next.subtitles.cues.map((c) =>
        c.start_ms >= at ? { ...c, start_ms: shift(c.start_ms), end_ms: shift(c.end_ms), words: c.words?.map((w) => ({ ...w, start_ms: shift(w.start_ms), end_ms: shift(w.end_ms) })) } : c,
      ),
    };
  }
  return next;
}

/** Splits the clip under `t` into two. Returns null when `t` is too close to a cut. */
export function splitAt(p: Project, t: number): Project | null {
  const span = spanAt(p, t);
  if (!span) return null;
  const offset = t - span.start;
  if (offset < MIN_CLIP_MS || span.end - t < MIN_CLIP_MS) return null;
  const cut = Math.round(sourceTime(span.clip, offset));
  const next = cloneProject(p);
  const video = next.video ?? [];
  const left: Clip = { ...span.clip, out_ms: cut };
  const right: Clip = { ...structuredClone(span.clip), id: newId('clip'), in_ms: cut, transition_in: null };
  // Keyframes are source times: keep each half's own (and the value at the cut for continuity).
  if (span.clip.crop?.length) {
    left.crop = span.clip.crop.filter((k) => k.at_ms <= cut);
    right.crop = span.clip.crop.filter((k) => k.at_ms >= cut);
    if (!left.crop.length) delete left.crop;
    if (!right.crop.length) right.crop = [{ ...span.clip.crop[span.clip.crop.length - 1]!, at_ms: cut }];
  }
  if (span.clip.zoom?.length) {
    left.zoom = span.clip.zoom.filter((k) => k.at_ms <= cut);
    right.zoom = span.clip.zoom.filter((k) => k.at_ms >= cut);
    if (!left.zoom.length) delete left.zoom;
    if (!right.zoom.length) delete right.zoom;
  }
  video.splice(span.index, 1, left, right);
  next.video = video;
  return next;
}

/** Removes a clip; everything after it moves up (ripple delete). */
export function deleteClip(p: Project, index: number): Project {
  const span = clipSpans(p)[index];
  if (!span) return p;
  const removed = span.end - span.start;
  const next = cloneProject(p);
  next.video = (next.video ?? []).filter((_, i) => i !== index);
  if (index === 0 && next.video[0]) next.video[0] = { ...next.video[0], transition_in: null };
  // Items inside the removed range go away with it; later ones ripple.
  next.overlays = (next.overlays ?? []).filter((o) => !(o.start_ms >= span.start && o.end_ms <= span.end));
  next.markers = (next.markers ?? []).filter((m) => !(m.at_ms >= span.start && m.at_ms < span.end));
  return clampToTimeline(ripple(next, span.end, -removed));
}

/**
 * Changes a clip edge. `edge` 'start' moves `in_ms`, 'end' moves `out_ms`; `sourceMs` is the new source time,
 * clamped to [0, sourceDuration] and a minimum length. Later items ripple by the length change.
 */
export function trimClip(p: Project, index: number, edge: 'start' | 'end', sourceMs: number, sourceDuration?: number | null): Project {
  const spans = clipSpans(p);
  const span = spans[index];
  if (!span) return p;
  const clip = span.clip;
  const speed = clip.speed ?? 1;
  const minSource = MIN_CLIP_MS * speed;
  const max = sourceDuration && sourceDuration > 0 ? sourceDuration : Number.POSITIVE_INFINITY;
  const next = cloneProject(p);
  const target = { ...clip };
  if (edge === 'start') target.in_ms = Math.round(Math.min(Math.max(0, sourceMs), clip.out_ms - minSource));
  else target.out_ms = Math.round(Math.max(Math.min(max, sourceMs), clip.in_ms + minSource));
  // Crop/zoom keys must stay inside the clip (the renderer rejects them otherwise).
  (next.video ?? [])[index] = fitKeyframesToClip(target);
  const delta = clipTimelineMs(target) - clipTimelineMs(clip);
  return clampToTimeline(ripple(next, span.end, delta));
}

/** Moves a clip to another position in the sequence (drag to reorder). */
export function moveClip(p: Project, from: number, to: number): Project {
  const video = [...(p.video ?? [])];
  if (from === to || from < 0 || from >= video.length) return p;
  const [clip] = video.splice(from, 1);
  video.splice(Math.max(0, Math.min(to, video.length)), 0, clip!);
  // A crossfade into the very first clip makes no sense.
  if (video[0]?.transition_in) video[0] = { ...video[0], transition_in: null };
  return { ...p, video };
}

/**
 * Ripple join: merges clip `index` with the next one when both show the same file without a gap in between
 * (typically the two halves of a split). Returns null when they cannot be joined.
 */
export function joinClips(p: Project, index: number): Project | null {
  const video = p.video ?? [];
  const a = video[index];
  const b = video[index + 1];
  if (!a || !b || !sameSource(a.source, b.source) || (a.speed ?? 1) !== (b.speed ?? 1)) return null;
  const frame = 1000 / (p.canvas.fps || 30);
  // The second part must continue the first one in the file (a gap in between is filled again).
  if (b.in_ms < a.out_ms - frame * 2 || b.out_ms <= a.in_ms) return null;
  const keys = <K extends { at_ms: number }>(x?: K[], y?: K[]) => {
    const all = [...(x ?? []), ...(y ?? []).filter((k) => !(x ?? []).some((e) => e.at_ms === k.at_ms))];
    return all.length ? all.sort((m, n) => m.at_ms - n.at_ms) : undefined;
  };
  const merged: Clip = { ...a, in_ms: a.in_ms, out_ms: b.out_ms };
  const crop = keys(a.crop, b.crop);
  const zoom = keys(a.zoom, b.zoom);
  if (crop) merged.crop = crop;
  else delete merged.crop;
  if (zoom) merged.zoom = zoom;
  else delete merged.zoom;
  const spans = clipSpans(p);
  const first = spans[index]!;
  const second = spans[index + 1]!;
  const next = { ...p, video: [...video.slice(0, index), merged, ...video.slice(index + 2)] };
  const delta = clipTimelineMs(merged) - (second.end - first.start);
  return clampToTimeline(ripple(next, second.end, delta));
}

/** Index of the gap a clip dragged to timeline time `t` should be inserted at. */
export function dropIndex(p: Project, t: number, dragged: number): number {
  const spans = clipSpans(p).filter((s) => s.index !== dragged);
  let i = 0;
  for (const s of spans) {
    if (t > (s.start + s.end) / 2) i++;
  }
  return i;
}

export function setClipSpeed(p: Project, index: number, speed: number): Project {
  const span = clipSpans(p)[index];
  if (!span) return p;
  const next = cloneProject(p);
  const clip = { ...span.clip, speed: Math.min(MAX_SPEED, Math.max(MIN_SPEED, speed)) };
  (next.video ?? [])[index] = clip;
  return clampToTimeline(ripple(next, span.end, clipTimelineMs(clip) - (span.end - span.start)));
}

/** Drops or trims items that would end behind the main timeline (the renderer rejects them). */
export function clampToTimeline(p: Project): Project {
  const total = timelineMs(p);
  if (total <= 0) return p;
  const next = { ...p };
  next.overlays = (p.overlays ?? []).filter((o) => o.start_ms < total).map((o) => (o.end_ms > total ? { ...o, end_ms: total } : o));
  next.audio = (p.audio ?? [])
    .filter((a) => a.start_ms < total)
    .map((a) => {
      const len = a.out_ms - (a.in_ms ?? 0);
      if (a.start_ms + len <= total) return a;
      const out = (a.in_ms ?? 0) + (total - a.start_ms);
      const fades = (a.fade_in_ms ?? 0) + (a.fade_out_ms ?? 0);
      const scale = fades > out - (a.in_ms ?? 0) ? (out - (a.in_ms ?? 0)) / fades : 1;
      return { ...a, out_ms: out, fade_in_ms: Math.floor((a.fade_in_ms ?? 0) * scale), fade_out_ms: Math.floor((a.fade_out_ms ?? 0) * scale) };
    });
  next.markers = (p.markers ?? []).filter((m) => m.at_ms <= total);
  if (p.subtitles?.cues) next.subtitles = { ...p.subtitles, cues: p.subtitles.cues.filter((c) => c.start_ms < total).map((c) => (c.end_ms > total ? { ...c, end_ms: total } : c)) };
  return next;
}

// ---------------------------------------------------------------------------------------------------------
// Snapping
// ---------------------------------------------------------------------------------------------------------

/** Nearest candidate within `threshold` ms, else `t`. */
export function snap(t: number, candidates: number[], threshold: number): { t: number; snapped: boolean } {
  let best = t;
  let dist = threshold;
  for (const c of candidates) {
    const d = Math.abs(c - t);
    if (d <= dist) {
      dist = d;
      best = c;
    }
  }
  return { t: best, snapped: best !== t };
}

/** Snap targets: playhead, clip edges, non-rejected markers and beats (already on the timeline). */
export function snapCandidates(p: Project, playhead: number, beats: number[] = []): number[] {
  const out = [0, playhead, timelineMs(p)];
  for (const s of clipSpans(p)) out.push(s.start, s.end);
  for (const m of p.markers ?? []) if (m.status !== 'rejected') out.push(m.at_ms);
  for (const a of p.audio ?? []) out.push(a.start_ms);
  return out.concat(beats);
}

// ---------------------------------------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------------------------------------

/**
 * True when the project is just the post's original video (one full-length clip, nothing added) – then
 * publishing needs no render.
 */
export function isPlainOriginal(p: Project, mediaId: string | null, durationMs: number | null): boolean {
  const video = p.video ?? [];
  const clip = video[0];
  if (video.length !== 1 || !clip || clip.source.kind !== 'media' || clip.source.id !== mediaId) return false;
  const full = clip.in_ms === 0 && (!durationMs || Math.abs(clip.out_ms - durationMs) < 50);
  const plainClip = (clip.speed ?? 1) === 1 && !clip.crop?.length && !clip.zoom?.length && (clip.volume ?? 1) === 1;
  const fx = p.audio_fx ?? {};
  const noFx = !fx.denoise && !fx.dereverb && (fx.loudness_lufs === null || fx.loudness_lufs === undefined || fx.loudness_lufs === -14);
  const nothingAdded =
    !(p.overlays ?? []).length && !(p.audio ?? []).length && !p.intro && !p.outro && !p.watermark && !(p.subtitles?.burn_in && p.subtitles.cues?.length);
  // Loudness normalisation alone is not worth re-encoding the upload; it changes nothing the user asked for.
  return full && plainClip && noFx && nothingAdded;
}

/** Every distinct source referenced by the project. */
export function projectSources(p: Project): MediaSource[] {
  const all: MediaSource[] = [
    ...(p.intro ? [p.intro.source] : []),
    ...(p.video ?? []).map((c) => c.source),
    ...(p.outro ? [p.outro.source] : []),
    ...(p.overlays ?? []).flatMap((o) => (o.source ? [o.source] : [])),
    ...(p.audio ?? []).map((a) => a.source),
    ...(p.watermark ? [p.watermark.source] : []),
  ];
  const seen = new Set<string>();
  return all.filter((s) => {
    const k = sourceKey(s);
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  });
}
