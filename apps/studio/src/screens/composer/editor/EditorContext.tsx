/**
 * Everything editor panels and the timeline need, through one hook: `useEditor()`.
 *
 * The playhead lives in a small external store (`clock`) so that playback (60 updates per second) only
 * re-renders what shows the time; read it with `usePlayhead()` or `clock.get()`.
 */
import { createContext, useContext, useSyncExternalStore } from 'react';
import type { Analysis, Trust } from '../../../lib/engine';
import type { Media, Post } from '../../../lib/hub';
import type { MarkerStatus, MediaSource, Project } from '../../../lib/project';
import type { AddMarkersOptions, MarkerInput } from './markers';
import type { SafeZonePlatform } from './safeZones';
import type { ProjectStore } from './store';

export type Clock = {
  get: () => number;
  set: (ms: number) => void;
  subscribe: (fn: () => void) => () => void;
};

export function createClock(initial = 0): Clock {
  let value = initial;
  const listeners = new Set<() => void>();
  return {
    get: () => value,
    set: (ms) => {
      const next = Math.max(0, ms);
      if (next === value) return;
      value = next;
      listeners.forEach((l) => l());
    },
    subscribe: (fn) => {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
  };
}

export type Selection = { kind: 'clip'; index: number } | { kind: 'marker'; id: string } | { kind: 'audio'; id: string } | { kind: 'overlay'; id: string } | null;

export type PreviewRenderState = {
  /** URL of the finished low-resolution render, played instead of the live preview. */
  src: string | null;
  running: boolean;
  progress: number;
  error: string | null;
};

export type EditorApi = {
  post: Post;
  /** The post's current video (the source of a fresh project). */
  media: Media | null;
  project: Project;
  store: ProjectStore;
  /** Shortcut for `store.update`. */
  update: ProjectStore['update'];
  trust: Trust;
  readOnly: boolean;
  /** Main timeline length in ms. */
  duration: number;

  clock: Clock;
  playing: boolean;
  play: () => void;
  pause: () => void;
  toggle: () => void;
  /** Moves the playhead (and the preview) to a timeline time. */
  seek: (ms: number) => void;

  selection: Selection;
  select: (s: Selection) => void;

  markers: {
    add: (markers: MarkerInput[], opts?: AddMarkersOptions) => void;
    setStatus: (id: string, status: MarkerStatus) => void;
    remove: (id: string) => void;
  };

  /** Local path of a source (downloads Hub media/assets once). */
  resolve: (source: MediaSource) => Promise<string>;
  /** Analysis of a video/audio source (waveform, beats, silences, scenes) once it is ready. */
  analysisFor: (source: MediaSource) => Analysis | null;
  /** Duration of a source file in ms, when known. */
  sourceDuration: (source: MediaSource) => number | null;

  safeZone: SafeZonePlatform | null;
  setSafeZone: (z: SafeZonePlatform | null) => void;
  snapping: boolean;

  previewRender: PreviewRenderState & { start: () => void; cancel: () => void; clear: () => void };
};

export const EditorContext = createContext<EditorApi | null>(null);

export function useEditor(): EditorApi {
  const ctx = useContext(EditorContext);
  if (!ctx) throw new Error('useEditor outside the editor');
  return ctx;
}

export function usePlayhead(clock: Clock): number {
  return useSyncExternalStore(clock.subscribe, clock.get);
}
