/**
 * Project store: the edited Project with undo/redo and dirty tracking against the last saved state.
 *
 * `update(fn, { coalesce })` applies a change; consecutive updates with the same `coalesce` key (a drag, a
 * slider) within a short time form one undo step.
 */
import { useCallback, useMemo, useReducer } from 'react';
import type { Project } from '../../../lib/project';

const HISTORY_LIMIT = 200;
const COALESCE_MS = 1000;

type State = {
  project: Project | null;
  past: Project[];
  future: Project[];
  /** JSON of the last saved (or loaded) project; null = nothing saved yet. */
  saved: string | null;
  lastKey: string | null;
  lastAt: number;
};

type Action =
  | { type: 'reset'; project: Project | null; saved: boolean }
  | { type: 'update'; fn: (p: Project) => Project; coalesce?: string; now: number }
  | { type: 'undo' }
  | { type: 'redo' }
  | { type: 'saved'; project?: Project | null };

const json = (p: Project | null) => (p ? JSON.stringify(p) : null);

function reducer(state: State, action: Action): State {
  switch (action.type) {
    case 'reset':
      return { project: action.project, past: [], future: [], saved: action.saved ? json(action.project) : json(action.project), lastKey: null, lastAt: 0 };
    case 'update': {
      if (!state.project) return state;
      const next = action.fn(state.project);
      if (next === state.project) return state;
      const merge = !!action.coalesce && action.coalesce === state.lastKey && action.now - state.lastAt < COALESCE_MS;
      const past = merge ? state.past : [...state.past, state.project].slice(-HISTORY_LIMIT);
      return { ...state, project: next, past, future: [], lastKey: action.coalesce ?? null, lastAt: action.now };
    }
    case 'undo': {
      const prev = state.past[state.past.length - 1];
      if (!prev || !state.project) return state;
      return { ...state, project: prev, past: state.past.slice(0, -1), future: [state.project, ...state.future], lastKey: null };
    }
    case 'redo': {
      const next = state.future[0];
      if (!next || !state.project) return state;
      return { ...state, project: next, past: [...state.past, state.project], future: state.future.slice(1), lastKey: null };
    }
    case 'saved': {
      const project = action.project === undefined ? state.project : action.project;
      return { ...state, project, saved: json(project) };
    }
  }
}

export type ProjectStore = {
  project: Project | null;
  dirty: boolean;
  canUndo: boolean;
  canRedo: boolean;
  update: (fn: (p: Project) => Project, opts?: { coalesce?: string }) => void;
  undo: () => void;
  redo: () => void;
  /** Replaces the project and clears history. `saved: false` keeps it dirty-free but marks nothing as stored. */
  reset: (project: Project | null) => void;
  /** Marks the current (or given) project as saved. */
  markSaved: (project?: Project | null) => void;
};

export function useProjectStore(initial: Project | null): ProjectStore {
  const [state, dispatch] = useReducer(reducer, initial, (p): State => ({ project: p, past: [], future: [], saved: json(p), lastKey: null, lastAt: 0 }));
  const update = useCallback((fn: (p: Project) => Project, opts?: { coalesce?: string }) => dispatch({ type: 'update', fn, coalesce: opts?.coalesce, now: Date.now() }), []);
  const undo = useCallback(() => dispatch({ type: 'undo' }), []);
  const redo = useCallback(() => dispatch({ type: 'redo' }), []);
  const reset = useCallback((project: Project | null) => dispatch({ type: 'reset', project, saved: true }), []);
  const markSaved = useCallback((project?: Project | null) => dispatch({ type: 'saved', project }), []);
  const current = json(state.project);
  return useMemo(
    () => ({
      project: state.project,
      dirty: current !== state.saved,
      canUndo: state.past.length > 0,
      canRedo: state.future.length > 0,
      update,
      undo,
      redo,
      reset,
      markSaved,
    }),
    [state, current, update, undo, redo, reset, markSaved],
  );
}
