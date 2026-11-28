/**
 * Burn-in subtitles for renders: turns the project's cues into an ASS file (via crates/transcribe) that the
 * renderer burns in when `subtitles.burn_in` is set. The subtitle package (E2) refines styles; renders call
 * `subtitlesAssFor` and need nothing else.
 */
import { transcribe, type TranscriptStyle } from '../../../lib/engine';
import type { Project, SubtitleStyle } from '../../../lib/project';

/** Maps the project's subtitle style onto the ASS writer's style. */
export function assStyle(style: SubtitleStyle | undefined, canvasHeight: number): TranscriptStyle {
  if (!style) return {};
  return {
    font_family: style.font,
    font_size: style.font_size,
    bold: style.bold,
    primary_color: style.primary_color,
    highlight_color: style.highlight_color,
    outline_color: style.outline_color,
    outline_width: style.outline_width,
    uppercase: style.uppercase,
    position: style.position,
    margin: style.margin_v !== undefined ? Math.round(style.margin_v * canvasHeight) : undefined,
    karaoke: style.karaoke ? 'word_highlight' : 'none',
  };
}

/** Path of an ASS file for the project's subtitles, or null when nothing is to be burned in. */
export async function subtitlesAssFor(p: Project): Promise<string | null> {
  const subs = p.subtitles;
  if (!subs?.burn_in || !subs.cues?.length) return null;
  const transcript = {
    language: 'de',
    segments: subs.cues.map((c) => ({
      start_ms: c.start_ms,
      end_ms: c.end_ms,
      text: c.text,
      words: (c.words?.length ? c.words : [{ start_ms: c.start_ms, end_ms: c.end_ms, text: c.text }]).map((w) => ({ ...w, prob: 1 })),
    })),
  };
  return transcribe.exportFile(transcript, 'ass', { style: assStyle(subs.style, p.canvas.height), width: p.canvas.width, height: p.canvas.height });
}
