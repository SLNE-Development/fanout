/**
 * Extra timeline lanes (zoom keyframes, subtitle styles …). A feature package registers a lane once at module
 * load; the timeline adds a labelled row of `height` px below the audio waveform and renders the component
 * absolutely positioned inside the scrolling track area:
 *
 * ```tsx
 * registerTimelineLane({ id: 'zoom', label: 'Zoom', height: 34, order: 10, component: ZoomLane });
 * function ZoomLane({ px, top, height }: TimelineLaneProps) { … left = timelineMs * px … }
 * ```
 *
 * `px` is pixels per timeline millisecond; `top`/`height` place the lane. Use `useEditor()` for the rest.
 * Pointer handlers should call `stopPropagation()` and capture the pointer, like the built-in tracks.
 */
import { useSyncExternalStore, type ComponentType } from 'react';

export type TimelineLaneProps = { px: number; top: number; height: number };
export type TimelineLane = { id: string; label: string; height: number; order?: number; component: ComponentType<TimelineLaneProps> };

const lanes = new Map<string, TimelineLane>();
const listeners = new Set<() => void>();
let snapshot: TimelineLane[] = [];

export function registerTimelineLane(lane: TimelineLane): () => void {
  lanes.set(lane.id, lane);
  snapshot = [...lanes.values()].sort((a, b) => (a.order ?? 100) - (b.order ?? 100));
  listeners.forEach((l) => l());
  return () => {
    if (lanes.get(lane.id) !== lane) return;
    lanes.delete(lane.id);
    snapshot = snapshot.filter((l) => l !== lane);
    listeners.forEach((l) => l());
  };
}

export function useTimelineLanes(): TimelineLane[] {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => snapshot,
  );
}
