/**
 * Optional hooks into other editor packages, found at build time.
 *
 * Long → Shorts uses two functions when the packages that own them are merged, and falls back otherwise:
 *
 * | Function | Owner | Fallback |
 * |---|---|---|
 * | `autoReframe(project, { width, height, trust })` → `Project` (or a Promise of it): adds crop keyframes that follow the subject for the target canvas | effects (E3) | a static centre crop |
 * | `defaultSubtitleStyle(channelIds)` → `SubtitleStyle` (or a Promise of it): the brand subtitle style | subtitles (E2) | cues are added, but not burned in |
 *
 * A package provides them by exporting a function with that name from a `.ts` module under `editor/` whose
 * file name contains `reframe` or `subtitle` (picked up by `import.meta.glob` below, no edit here needed), or
 * by calling `provideAiIntegration({...})` once at module load.
 */
import type { Trust } from '../../../lib/engine';
import type { Project, SubtitleStyle } from '../../../lib/project';

export type AutoReframe = (project: Project, opts: { width: number; height: number; trust: Trust }) => Project | Promise<Project>;
export type DefaultSubtitleStyle = (channelIds: string[]) => SubtitleStyle | null | undefined | Promise<SubtitleStyle | null | undefined>;

export type AiIntegrations = { autoReframe?: AutoReframe; defaultSubtitleStyle?: DefaultSubtitleStyle };

const provided: AiIntegrations = {};

/** Lets another package hand its functions over explicitly. */
export function provideAiIntegration(fns: AiIntegrations) {
  Object.assign(provided, fns);
}

// Build-time discovery: an empty object when no such module exists yet.
const modules = import.meta.glob<Record<string, unknown>>(['../editor/**/*[Rr]eframe*.ts', '../editor/**/*[Ss]ubtitle*.ts', '!../editor/**/*.test.ts'], { eager: true });

function find<T>(name: string): T | undefined {
  for (const mod of Object.values(modules)) {
    const fn = mod[name];
    if (typeof fn === 'function') return fn as T;
  }
  return undefined;
}

export function integrations(): AiIntegrations {
  return {
    autoReframe: provided.autoReframe ?? find<AutoReframe>('autoReframe'),
    defaultSubtitleStyle: provided.defaultSubtitleStyle ?? find<DefaultSubtitleStyle>('defaultSubtitleStyle'),
  };
}
