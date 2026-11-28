/**
 * Panel registry of the editor. Feature packages add a side panel ("Untertitel", "Effekte", "Musik", "KI" …)
 * by registering it once at module load and importing that module from `extensions.ts` – Composer.tsx and
 * the workspace stay untouched:
 *
 * ```tsx
 * // editor/panels/SubtitlesPanel.tsx
 * registerEditorPanel({ id: 'subtitles', label: 'Untertitel', icon: <Captions />, order: 30, component: SubtitlesPanel });
 * function SubtitlesPanel() {
 *   const { project, update, playhead, markers, resolve } = useEditor();
 *   …
 * }
 * ```
 *
 * Panels get everything through `useEditor()` (EditorContext.tsx): the project and its `update`, the playhead
 * and player controls, the marker API, source resolution and analysis results.
 */
import { useSyncExternalStore, type ComponentType, type ReactNode } from 'react';

export type EditorPanel = {
  /** Unique, stable id (also the tab value). */
  id: string;
  /** German tab label. */
  label: string;
  icon?: ReactNode;
  /** Sort order; built-ins use 10, 20, … */
  order?: number;
  component: ComponentType;
};

const panels = new Map<string, EditorPanel>();
const listeners = new Set<() => void>();
let snapshot: EditorPanel[] = [];

function publish() {
  snapshot = [...panels.values()].sort((a, b) => (a.order ?? 100) - (b.order ?? 100) || a.label.localeCompare(b.label, 'de'));
  listeners.forEach((l) => l());
}

/** Adds (or replaces) a panel. Returns a function that removes it again. */
export function registerEditorPanel(panel: EditorPanel): () => void {
  panels.set(panel.id, panel);
  publish();
  return () => {
    if (panels.get(panel.id) === panel) {
      panels.delete(panel.id);
      publish();
    }
  };
}

export function useEditorPanels(): EditorPanel[] {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => snapshot,
  );
}
