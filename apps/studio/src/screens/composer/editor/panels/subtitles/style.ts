/**
 * Subtitle looks: defaults, the shipped Shorts presets, and the mapping onto the ASS writer's style (used by
 * the burn-in and mirrored by the live preview overlay).
 */
import type { TranscriptStyle } from '../../../../../lib/engine';
import type { KaraokeMode, SubtitlePosition, SubtitleStyle } from '../../../../../lib/project';

/** Every field of a style with defaults applied (defaults = `SubtitleStyle::default()` in crates/media). */
export type FullStyle = {
  font: string;
  font_size: number;
  primary_color: string;
  highlight_color: string;
  outline_color: string;
  outline_width: number;
  bold: boolean;
  uppercase: boolean;
  karaoke_mode: KaraokeMode;
  position: SubtitlePosition;
  margin_v: number;
  max_chars_per_line: number;
  max_lines: number;
  shadow: number;
  back_color: string;
  background_box: boolean;
  font_source: SubtitleStyle['font_source'];
};

export const DEFAULT_STYLE: FullStyle = {
  font: 'Arial',
  font_size: 72,
  primary_color: '#FFFFFF',
  highlight_color: '#FFD400',
  outline_color: '#000000',
  outline_width: 4,
  bold: false,
  uppercase: false,
  karaoke_mode: 'none',
  position: 'bottom',
  margin_v: 0.12,
  max_chars_per_line: 24,
  max_lines: 2,
  shadow: 0,
  back_color: '#00000080',
  background_box: false,
  font_source: null,
};

export function fullStyle(s: SubtitleStyle | undefined | null): FullStyle {
  const d = DEFAULT_STYLE;
  return {
    font: s?.font || d.font,
    font_size: s?.font_size ?? d.font_size,
    primary_color: s?.primary_color ?? d.primary_color,
    highlight_color: s?.highlight_color ?? d.highlight_color,
    outline_color: s?.outline_color ?? d.outline_color,
    outline_width: s?.outline_width ?? d.outline_width,
    bold: s?.bold ?? d.bold,
    uppercase: s?.uppercase ?? d.uppercase,
    karaoke_mode: s?.karaoke_mode ?? (s?.karaoke ? 'word_highlight' : 'none'),
    position: s?.position ?? d.position,
    margin_v: s?.margin_v ?? d.margin_v,
    max_chars_per_line: s?.max_chars_per_line ?? d.max_chars_per_line,
    max_lines: s?.max_lines ?? d.max_lines,
    shadow: s?.shadow ?? d.shadow,
    back_color: s?.back_color ?? d.back_color,
    background_box: s?.background_box ?? d.background_box,
    font_source: s?.font_source ?? null,
  };
}

/** Stores a full style back as a project style (`karaoke` kept for older readers). */
export function toProjectStyle(f: FullStyle): SubtitleStyle {
  return { ...f, karaoke: f.karaoke_mode !== 'none', font_source: f.font_source ?? null };
}

/** Horizontal safe margin in px of the script resolution (60 px at 1080 wide, as crates/transcribe). */
export const marginH = (width: number) => Math.round(width * 0.0556);

/** Maps the project style onto the ASS writer's style for a canvas. */
export function toAssStyle(style: SubtitleStyle | undefined | null, width: number, height: number): TranscriptStyle {
  const f = fullStyle(style);
  return {
    font_family: f.font,
    font_size: Math.round(f.font_size),
    bold: f.bold,
    primary_color: f.primary_color,
    highlight_color: f.highlight_color,
    outline_color: f.outline_color,
    back_color: f.back_color,
    outline_width: f.outline_width,
    shadow: f.shadow,
    position: f.position,
    margin: Math.round(f.margin_v * height),
    margin_h: marginH(width),
    max_chars_per_line: Math.max(1, Math.round(f.max_chars_per_line)),
    max_lines: Math.max(1, Math.round(f.max_lines)),
    uppercase: f.uppercase,
    karaoke: f.karaoke_mode,
    background_box: f.background_box,
  };
}

export const KARAOKE_LABEL: Record<KaraokeMode, string> = {
  none: 'Ohne Animation',
  karaoke: 'Gesprochenes einfärben',
  word_highlight: 'Aktuelles Wort hervorheben',
  word_pop: 'Aktuelles Wort springt',
};

export type StylePreset = { id: string; name: string; style: SubtitleStyle; builtin?: boolean };

/** Sizes are px at a 1920 px tall canvas; `scaledPreset` adapts them to the project. */
export const BUILTIN_PRESETS: StylePreset[] = [
  {
    id: 'builtin:bold-yellow',
    name: 'Bold Gelb',
    builtin: true,
    style: { font: 'Arial Black', font_size: 96, bold: true, uppercase: true, primary_color: '#FFFFFF', highlight_color: '#FFD400', outline_color: '#000000', outline_width: 6, shadow: 3, back_color: '#000000A0', karaoke_mode: 'word_highlight', karaoke: true, position: 'center', margin_v: 0.3, max_chars_per_line: 16, max_lines: 2 },
  },
  {
    id: 'builtin:karaoke-white-green',
    name: 'Karaoke Weiß/Grün',
    builtin: true,
    style: { font: 'Arial', font_size: 84, bold: true, uppercase: false, primary_color: '#FFFFFF', highlight_color: '#3DDC84', outline_color: '#000000', outline_width: 5, shadow: 0, karaoke_mode: 'karaoke', karaoke: true, position: 'bottom', margin_v: 0.2, max_chars_per_line: 22, max_lines: 2 },
  },
  {
    id: 'builtin:word-pop',
    name: 'Wort-Pop',
    builtin: true,
    style: { font: 'Arial Black', font_size: 104, bold: true, uppercase: true, primary_color: '#FFFFFF', highlight_color: '#FF3EA5', outline_color: '#000000', outline_width: 7, shadow: 0, karaoke_mode: 'word_pop', karaoke: true, position: 'center', margin_v: 0.3, max_chars_per_line: 14, max_lines: 2 },
  },
  {
    id: 'builtin:box',
    name: 'Box Schwarz',
    builtin: true,
    style: { font: 'Arial', font_size: 64, bold: true, uppercase: false, primary_color: '#FFFFFF', highlight_color: '#FFD400', outline_color: '#000000', outline_width: 14, back_color: '#000000C0', background_box: true, karaoke_mode: 'none', karaoke: false, position: 'bottom', margin_v: 0.18, max_chars_per_line: 28, max_lines: 2 },
  },
  {
    id: 'builtin:minimal',
    name: 'Minimal unten',
    builtin: true,
    style: { font: 'Arial', font_size: 56, bold: false, uppercase: false, primary_color: '#FFFFFF', highlight_color: '#FFFFFF', outline_color: '#000000', outline_width: 2, shadow: 2, back_color: '#00000080', karaoke_mode: 'none', karaoke: false, position: 'bottom', margin_v: 0.08, max_chars_per_line: 32, max_lines: 2 },
  },
];

/** A preset's style for a canvas: sizes scale with the shorter canvas side (presets are made for 1080×1920). */
export function scaledPreset(preset: StylePreset, canvas: { width: number; height: number }): SubtitleStyle {
  if (!preset.builtin) return structuredClone(preset.style);
  const ref = 1080;
  const k = Math.min(canvas.width, canvas.height) / ref;
  const landscape = canvas.width > canvas.height;
  const s = structuredClone(preset.style);
  s.font_size = Math.round((s.font_size ?? 72) * k);
  s.outline_width = Math.round((s.outline_width ?? 4) * k * 10) / 10;
  s.shadow = Math.round((s.shadow ?? 0) * k * 10) / 10;
  // Wide videos have room for longer lines and keep subtitles in the lower third.
  if (landscape) {
    s.max_chars_per_line = Math.round((s.max_chars_per_line ?? 24) * 1.7);
    if (s.position === 'center') s.position = 'bottom';
    s.margin_v = Math.min(s.margin_v ?? 0.12, 0.1);
  }
  return s;
}

/** Fonts that exist on practically every Windows/macOS machine (libass finds them as system fonts). */
export const SYSTEM_FONTS = ['Arial', 'Arial Black', 'Verdana', 'Tahoma', 'Trebuchet MS', 'Georgia', 'Impact', 'Segoe UI', 'Helvetica', 'Futura', 'Montserrat', 'Roboto'];

/** `#RRGGBB` part and opacity (0..1) of a `#RRGGBB[AA]` colour. */
export function splitColor(c: string): { hex: string; alpha: number } {
  const h = c.replace('#', '');
  const hex = `#${(h.slice(0, 6) || '000000').padEnd(6, '0')}`.toUpperCase();
  const alpha = h.length === 8 ? parseInt(h.slice(6, 8), 16) / 255 : 1;
  return { hex, alpha: Number.isFinite(alpha) ? alpha : 1 };
}

export function joinColor(hex: string, alpha: number): string {
  const a = Math.round(Math.min(1, Math.max(0, alpha)) * 255);
  const base = hex.replace('#', '').slice(0, 6).toUpperCase();
  return a >= 255 ? `#${base}` : `#${base}${a.toString(16).padStart(2, '0').toUpperCase()}`;
}
