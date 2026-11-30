import { useSyncExternalStore } from 'react';
import type { Cue, Project, SubtitleStyle, Subtitles } from '../../../../../lib/project';
import { useEditor, type Clock } from '../../EditorContext';
import type { CueLimits } from './cues';
import { fullStyle } from './style';

export function withSubtitles(p: Project, fn: (s: Subtitles) => Subtitles): Project {
  return { ...p, subtitles: fn(p.subtitles ?? {}) };
}

/** The project's subtitles plus setters (each change is one undo step, sliders/drags coalesce). */
export function useSubtitles() {
  const ed = useEditor();
  const subs = ed.project.subtitles ?? null;
  const cues = subs?.cues ?? [];
  const style = fullStyle(subs?.style);
  const limits: CueLimits = { maxChars: style.max_chars_per_line, maxLines: style.max_lines };
  const opts = (coalesce?: string) => (coalesce ? { coalesce } : undefined);
  return {
    ed,
    subs,
    cues,
    style,
    limits,
    setCues: (fn: (c: Cue[]) => Cue[], coalesce?: string) => ed.update((p) => withSubtitles(p, (s) => ({ ...s, cues: fn(s.cues ?? []) })), opts(coalesce)),
    patch: (patch: Partial<Subtitles>, coalesce?: string) => ed.update((p) => withSubtitles(p, (s) => ({ ...s, ...patch })), opts(coalesce)),
    patchStyle: (patch: Partial<SubtitleStyle>, coalesce?: string) =>
      ed.update((p) => withSubtitles(p, (s) => ({ ...s, style: { ...(s.style ?? {}), ...patch } })), opts(coalesce)),
  };
}

/** Index of the cue under the playhead; re-renders only when it changes. */
export function useActiveCue(clock: Clock, cues: Cue[]): number {
  return useSyncExternalStore(clock.subscribe, () => {
    const t = clock.get();
    return cues.findIndex((c) => t >= c.start_ms && t < c.end_ms);
  });
}
