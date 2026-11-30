/**
 * Marker API – the shared way for analysis, subtitles, AI and music packages to put suggestions on the
 * timeline. Markers are timeline times; suggestions start as `pending` and the user accepts or rejects them.
 *
 * ```ts
 * const { markers } = useEditor();
 * markers.add([{ at_ms: 1200, kind: 'filler', duration_ms: 300, label: 'ähm' }], { origin: 'transcript', replace: true });
 * markers.setStatus(id, 'accepted');
 * ```
 */
import type { Marker, MarkerKind, MarkerStatus, Project } from '../../../lib/project';
import { newId } from './ops';

export type MarkerInput = Omit<Marker, 'id' | 'status'> & { id?: string; status?: MarkerStatus };

export type AddMarkersOptions = {
  /** Stored on every new marker (`analysis`, `transcript`, `ai`, `music` …). */
  origin?: string;
  /** Removes earlier *pending* markers with the same origin (and kinds) first – re-running an analysis. */
  replace?: boolean;
};

export const MARKER_LABEL: Record<MarkerKind, string> = {
  beat: 'Beat',
  cut_suggestion: 'Schnittvorschlag',
  filler: 'Füllwort',
  silence: 'Pause',
  highlight: 'Highlight',
};

/** CSS colour per kind (theme tokens). */
export const MARKER_COLOR: Record<MarkerKind, string> = {
  beat: 'var(--accent)',
  cut_suggestion: 'var(--warning)',
  filler: 'var(--danger)',
  silence: 'var(--muted)',
  highlight: 'var(--success)',
};

export function addMarkers(p: Project, input: MarkerInput[], opts: AddMarkersOptions = {}): Project {
  const kinds = new Set(input.map((m) => m.kind));
  let markers = p.markers ?? [];
  if (opts.replace) {
    markers = markers.filter((m) => !(m.origin === (opts.origin ?? null) && kinds.has(m.kind) && (m.status ?? 'pending') === 'pending'));
  }
  const added: Marker[] = input.map((m) => ({
    ...m,
    at_ms: Math.max(0, Math.round(m.at_ms)),
    duration_ms: m.duration_ms ?? null,
    id: m.id ?? newId('mrk'),
    status: m.status ?? 'pending',
    origin: m.origin ?? opts.origin ?? null,
  }));
  return { ...p, markers: [...markers, ...added].sort((a, b) => a.at_ms - b.at_ms) };
}

export function setMarkerStatus(p: Project, id: string, status: MarkerStatus): Project {
  return { ...p, markers: (p.markers ?? []).map((m) => (m.id === id ? { ...m, status } : m)) };
}

export function updateMarker(p: Project, id: string, patch: Partial<Marker>): Project {
  return { ...p, markers: (p.markers ?? []).map((m) => (m.id === id ? { ...m, ...patch, id } : m)).sort((a, b) => a.at_ms - b.at_ms) };
}

export function removeMarkers(p: Project, predicate: (m: Marker) => boolean): Project {
  return { ...p, markers: (p.markers ?? []).filter((m) => !predicate(m)) };
}

export function markersOf(p: Project, kind?: MarkerKind, status?: MarkerStatus): Marker[] {
  return (p.markers ?? []).filter((m) => (!kind || m.kind === kind) && (!status || (m.status ?? 'pending') === status));
}
