/**
 * Burn-in subtitles for renders: turns the project's cues into an ASS file (via crates/transcribe) that the
 * renderer burns in. Whether a render burns them in depends on the preset (`subtitles.burn_in_presets`,
 * default: yes for TikTok/Reels/Shorts, no for YouTube long-form). Renders call `projectForPreset` and
 * `subtitlesAssFor` and need nothing else; the subtitle package lives in `panels/subtitles/`.
 */
import { transcribe, type Preset, type Transcript, type TranscriptStyle, type Trust } from '../../../lib/engine';
import type { Cue, Project, SubtitleStyle, Subtitles } from '../../../lib/project';
import { toAssStyle } from './panels/subtitles/style';
import { resolveSource } from './resolve';

/** Maps the project's subtitle style onto the ASS writer's style. */
export function assStyle(style: SubtitleStyle | undefined, canvasWidth: number, canvasHeight: number): TranscriptStyle {
  return toAssStyle(style, canvasWidth, canvasHeight);
}

/** Presets that burn subtitles in unless the user says otherwise (YouTube long-form gets a caption track). */
export const BURN_IN_DEFAULT: Record<Preset, boolean> = { tiktok: true, reels: true, shorts: true, youtube: false, master: true, preview: true };

/** Whether a render with `preset` burns the subtitles in. Without a preset the general switch decides. */
export function burnInFor(subs: Subtitles | null | undefined, preset?: Preset): boolean {
  if (!subs?.cues?.length) return false;
  if (!preset || preset === 'preview' || preset === 'master') return !!subs.burn_in;
  return subs.burn_in_presets?.[preset] ?? (!!subs.burn_in && BURN_IN_DEFAULT[preset]);
}

/**
 * The project as rendered for `presets` (one file used by several platforms): `burn_in` is set when any of
 * them burns the subtitles in. Pass the result on to `subtitlesAssFor(p)` without a preset.
 */
export function projectForPreset(p: Project, presets: Preset[]): Project {
  if (!p.subtitles) return p;
  const subs = p.subtitles;
  const burn = presets.some((preset) => burnInFor(subs, preset));
  return burn === !!p.subtitles.burn_in ? p : { ...p, subtitles: { ...p.subtitles, burn_in: burn } };
}

/** The cues as a transcript for the exporters (one segment per cue keeps the cue boundaries). */
export function cuesToTranscript(cues: Cue[], language = 'de'): Transcript {
  return {
    language,
    segments: cues.map((c) => ({
      start_ms: Math.round(c.start_ms),
      end_ms: Math.round(c.end_ms),
      text: c.text,
      words: (c.words?.length ? c.words : []).map((w) => ({ start_ms: Math.round(w.start_ms), end_ms: Math.round(w.end_ms), text: w.text, prob: 1 })),
    })),
  };
}

/**
 * Path of an ASS file for the project's subtitles, or null when nothing is to be burned in (for `preset`).
 * A brand font (`style.font_source`) is shipped with the file. `trust` gates which font files may be read.
 */
export async function subtitlesAssFor(p: Project, preset?: Preset, trust: Trust = 'restricted'): Promise<string | null> {
  const subs = p.subtitles;
  if (!subs || !burnInFor(subs, preset)) return null;
  const style = subs.style;
  const fontFile = style?.font_source ? await resolveSource(style.font_source, trust).catch(() => null) : null;
  return transcribe.exportFile(
    cuesToTranscript(subs.cues ?? [], subs.language ?? 'de'),
    'ass',
    { style: assStyle(style, p.canvas.width, p.canvas.height), width: p.canvas.width, height: p.canvas.height, font_file: fontFile },
    trust,
  );
}
