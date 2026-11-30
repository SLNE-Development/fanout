/**
 * The editor functions long → shorts builds on:
 *
 * | Function | Owner |
 * |---|---|
 * | `autoReframe(project, { width, height, trust })` → `Promise<Project>`: crop keyframes that follow the subject for the target canvas | effects (E3, `editor/panels/effects/reframe.ts`) |
 * | `defaultSubtitleStyle(channelIds)` → `Promise<SubtitleStyle \| null>`: the channel's brand subtitle style | subtitles (E2, `editor/panels/subtitles/auto.ts`) |
 *
 * Both run locally. Kept behind one function so tests can swap them (`provideAiIntegration`).
 */
import type { Trust } from '../../../lib/engine';
import type { Project, SubtitleStyle } from '../../../lib/project';
import { autoReframe } from '../editor/panels/effects/reframe';
import { defaultSubtitleStyle } from '../editor/panels/subtitles/auto';

export type AutoReframe = (project: Project, opts: { width: number; height: number; trust: Trust }) => Project | Promise<Project>;
export type DefaultSubtitleStyle = (channelIds: string[]) => SubtitleStyle | null | undefined | Promise<SubtitleStyle | null | undefined>;

export type AiIntegrations = { autoReframe: AutoReframe; defaultSubtitleStyle: DefaultSubtitleStyle };

const provided: Partial<AiIntegrations> = {};

/** Replaces the functions (tests). */
export function provideAiIntegration(fns: Partial<AiIntegrations>) {
  Object.assign(provided, fns);
}

export function integrations(): AiIntegrations {
  return {
    autoReframe: provided.autoReframe ?? autoReframe,
    defaultSubtitleStyle: provided.defaultSubtitleStyle ?? defaultSubtitleStyle,
  };
}
