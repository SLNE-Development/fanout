/**
 * Small shared runtime state of the subtitle package: the selected cue (shared by the cue list and the
 * timeline track) and range playback ("Anhören").
 */
import { useSyncExternalStore } from 'react';
import type { EditorApi } from '../../EditorContext';

let selected: number | null = null;
const listeners = new Set<() => void>();

export const cueSelection = {
  get: () => selected,
  set: (index: number | null) => {
    if (index === selected) return;
    selected = index;
    listeners.forEach((l) => l());
  },
  subscribe: (fn: () => void) => {
    listeners.add(fn);
    return () => listeners.delete(fn);
  },
};

export function useSelectedCue(): number | null {
  return useSyncExternalStore(cueSelection.subscribe, cueSelection.get);
}

let stopRange: (() => void) | null = null;

/** Plays the timeline from `from` and pauses at `to` (or when the user seeks/pauses). */
export function playRange(ed: Pick<EditorApi, 'seek' | 'play' | 'pause' | 'clock'>, from: number, to: number) {
  stopRange?.();
  ed.seek(Math.max(0, from));
  ed.play();
  let last = ed.clock.get();
  const unsubscribe = ed.clock.subscribe(() => {
    const t = ed.clock.get();
    // A jump backwards or far ahead means the user took over.
    if (t >= to || t < last - 50 || t > last + 2000) {
      if (t >= to) ed.pause();
      stop();
    }
    last = t;
  });
  const stop = () => {
    unsubscribe();
    if (stopRange === stop) stopRange = null;
  };
  stopRange = stop;
}
