/**
 * Cut suggestions ("Pausen & Füllwörter") as timeline markers: filler words and pauses from the transcript
 * (`suggest_cuts` in crates/transcribe, already in timeline times because the cues are) plus silences from the
 * audio analysis where no speech was transcribed.
 */
import type { CutSuggestion } from '../../../../../lib/engine';
import type { Marker } from '../../../../../lib/project';
import type { MarkerInput } from '../../markers';
import type { Range } from './rippleCut';

export const CUT_ORIGIN = 'cuts';
/** Silence kept on each side of a cut pause so speech does not sound clipped (as crates/transcribe). */
export const KEEP_MS = 150;
/** Cuts shorter than this are not worth suggesting. */
const MIN_CUT_MS = 120;

const overlaps = (a: Range, b: Range) => a.start_ms < b.end_ms && b.start_ms < a.end_ms;

export function cutMarkers(transcript: CutSuggestion[], silences: Range[], thresholdMs: number): MarkerInput[] {
  const out: MarkerInput[] = [];
  for (const c of transcript) {
    const duration = Math.round(c.end_ms - c.start_ms);
    if (duration < MIN_CUT_MS && c.kind.kind === 'pause') continue;
    if (c.kind.kind === 'filler') {
      out.push({ at_ms: c.start_ms, duration_ms: duration, kind: 'filler', label: c.kind.word, score: c.kind.confidence === 'high' ? 1 : 0.5 });
    } else {
      out.push({ at_ms: c.start_ms, duration_ms: duration, kind: 'silence', label: 'Pause', score: 1 });
    }
  }
  const taken: Range[] = out.map((m) => ({ start_ms: m.at_ms, end_ms: m.at_ms + (m.duration_ms ?? 0) }));
  for (const s of silences) {
    if (s.end_ms - s.start_ms < thresholdMs) continue;
    const r = { start_ms: s.start_ms + KEEP_MS, end_ms: s.end_ms - KEEP_MS };
    if (r.end_ms - r.start_ms < MIN_CUT_MS || taken.some((t) => overlaps(t, r))) continue;
    out.push({ at_ms: r.start_ms, duration_ms: r.end_ms - r.start_ms, kind: 'silence', label: 'Stille', score: 0.8 });
  }
  return out.sort((a, b) => a.at_ms - b.at_ms);
}

export const isCutMarker = (m: Marker) => m.origin === CUT_ORIGIN && (m.kind === 'filler' || m.kind === 'silence') && (m.duration_ms ?? 0) > 0;

export const markerRange = (m: Marker): Range => ({ start_ms: m.at_ms, end_ms: m.at_ms + (m.duration_ms ?? 0) });

/** The pause length a silence marker stands for (the cut plus the kept edges). */
export const pauseLength = (m: Marker) => (m.duration_ms ?? 0) + (m.kind === 'silence' ? 2 * KEEP_MS : 0);
