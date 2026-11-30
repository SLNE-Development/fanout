/** Small UI state shared by the effects panel, the preview layer and the zoom lane. */
import { useSyncExternalStore } from 'react';

export type EffectsUi = {
  /** Shows the whole source with the crop frame over it, so the frame can be dragged. */
  editCrop: boolean;
};

let state: EffectsUi = { editCrop: false };
const listeners = new Set<() => void>();

export const effectsUi = {
  get: () => state,
  set: (patch: Partial<EffectsUi>) => {
    state = { ...state, ...patch };
    listeners.forEach((l) => l());
  },
  subscribe: (fn: () => void) => {
    listeners.add(fn);
    return () => {
      listeners.delete(fn);
    };
  },
};

export function useEffectsUi(): EffectsUi {
  return useSyncExternalStore(effectsUi.subscribe, effectsUi.get);
}
