/**
 * Subtitles without the panel: the channel's brand style and a one-shot "transcribe and add subtitles" for
 * pipelines (long → shorts, "Aus Clips erstellen"). Transcription runs locally with whisper.cpp.
 */
import { settings as engineSettings, transcribe, type Trust } from '../../../../../lib/engine';
import type { MediaSource, Project, SubtitleStyle } from '../../../../../lib/project';
import { queryClient } from '../../../../../lib/query';
import { engineKeys } from '../../../../MediaSettings';
import { resolveSource } from '../../resolve';
import { buildCues } from './cues';
import { defaultStyleFor } from './presets';
import { BUILTIN_PRESETS, fullStyle, scaledPreset } from './style';
import { transcribeProject, type TranscribeProgress } from './transcripts';
import { withSubtitles } from './useSubtitles';

const loadSettings = () => queryClient.fetchQuery({ queryKey: engineKeys.settings, queryFn: engineSettings.get, staleTime: Infinity });

/**
 * Integration contract (screens/composer/ai/integrations.ts): the default subtitle style of the first channel
 * that has one, or `null`.
 */
export async function defaultSubtitleStyle(channelIds: string[]): Promise<SubtitleStyle | null> {
  return defaultStyleFor(await loadSettings(), channelIds);
}

/** The shipped look for a canvas: bold yellow words for vertical videos, minimal for landscape. */
export function fallbackStyle(canvas: { width: number; height: number }): SubtitleStyle {
  const id = canvas.height > canvas.width ? 'builtin:bold-yellow' : 'builtin:minimal';
  return scaledPreset(BUILTIN_PRESETS.find((p) => p.id === id)!, canvas);
}

/** Thrown when subtitles cannot be made on this computer (no speech model); the caller skips the step. */
export class SubtitlesUnavailable extends Error {}

export type AutoSubtitles = { project: Project; cues: number };

/**
 * Transcribes the project's speech and adds subtitles in the channel's style (else the shipped look for the
 * canvas). `burnIn` decides the general switch; per platform the defaults in editor/subtitles.ts apply (burned
 * in for TikTok/Reels/Shorts, a caption track for YouTube long-form).
 */
export async function autoSubtitles(
  project: Project,
  opts: { trust: Trust; channelIds?: string[]; burnIn: boolean; resolve?: (s: MediaSource) => Promise<string>; onProgress?: (p: TranscribeProgress) => void },
): Promise<AutoSubtitles> {
  const settings = await loadSettings();
  const model = settings.whisper_model || 'small';
  const language = settings.whisper_language || 'de';
  const models = await transcribe.models();
  if (!models.find((m) => m.id === model)?.downloaded) throw new SubtitlesUnavailable('Sprachmodell nicht geladen');
  const run = transcribeProject(project, { model, language, trust: opts.trust, resolve: opts.resolve ?? ((s) => resolveSource(s, opts.trust)) }, (p) => opts.onProgress?.(p));
  const { words, language: detected } = await run.promise;
  if (!words.length) return { project, cues: 0 };
  const style = defaultStyleFor(settings, opts.channelIds ?? []) ?? fallbackStyle(project.canvas);
  const f = fullStyle(style);
  const cues = buildCues(words, { maxChars: f.max_chars_per_line, maxLines: f.max_lines });
  const next = withSubtitles(project, (s) => ({
    ...s,
    cues,
    style,
    burn_in: opts.burnIn,
    language: detected && detected !== 'auto' ? detected : language === 'auto' ? 'de' : language,
    youtube_captions: s.youtube_captions ?? true,
  }));
  return { project: next, cues: cues.length };
}
