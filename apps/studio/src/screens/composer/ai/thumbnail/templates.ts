/** Thumbnail templates: starting points that put the title, brand colours and fonts into a layout. */
import { DEFAULT_DOC, shapeLayer, textLayer, type ThumbDoc } from './compose';

export type Brand = { colors: string[]; font: string | null };

export type Template = { id: string; label: string; needsCutout?: boolean; build: (headline: string, brand: Brand) => ThumbDoc };

const accent = (b: Brand, i = 0, fallback = '#FFD400') => b.colors[i] ?? fallback;
const font = (b: Brand) => (b.font ? `"${b.font}", Impact, "Arial Black", sans-serif` : undefined);

/** Splits a headline into at most `lines` balanced lines (thumbnails read better with short lines). */
export function breakHeadline(text: string, lines = 2): string {
  const words = text.trim().split(/\s+/).filter(Boolean);
  if (words.length <= 2 || lines <= 1) return words.join(' ');
  const total = words.join(' ').length;
  const out: string[] = [];
  let cur: string[] = [];
  for (const w of words) {
    cur.push(w);
    if (out.length < lines - 1 && cur.join(' ').length >= total / lines) {
      out.push(cur.join(' '));
      cur = [];
    }
  }
  if (cur.length) out.push(cur.join(' '));
  return out.join('\n');
}

/** Short version of a title for the thumbnail (first few words, no trailing punctuation). */
export function headlineFrom(title: string, maxWords = 5): string {
  const words = title.replace(/[|–—:]+.*$/, '').trim().split(/\s+/).filter(Boolean);
  return (words.length ? words : ['Dein', 'Titel']).slice(0, maxWords).join(' ').replace(/[.,;!?]+$/, '');
}

const base = (): ThumbDoc => structuredClone(DEFAULT_DOC);

export const TEMPLATES: Template[] = [
  {
    id: 'classic',
    label: 'Klassisch',
    build: (h, b) => ({
      ...base(),
      layers: [textLayer({ text: breakHeadline(h), x: 0.05, y: 0.72, align: 'left', size: 120, color: accent(b), font: font(b) })],
    }),
  },
  {
    id: 'face',
    label: 'Person im Fokus',
    needsCutout: true,
    build: (h, b) => ({
      ...base(),
      background: { ...base().background, mode: 'blur', blur: 22, dim: 0.35 },
      cutout: { ...base().cutout, enabled: true, outline: 10, outlineColor: '#FFFFFF', glow: 0, scale: 1.08, dx: 0.18, dy: 0.04 },
      layers: [textLayer({ text: breakHeadline(h, 3), x: 0.05, y: 0.5, align: 'left', size: 104, color: '#FFFFFF', outlineColor: '#000000', font: font(b) })],
    }),
  },
  {
    id: 'color',
    label: 'Farbfläche',
    needsCutout: true,
    build: (h, b) => ({
      ...base(),
      background: { mode: 'color', color: accent(b, 0, '#1E3AFF'), color2: accent(b, 1, '#0A0F2C'), blur: 0, dim: 0 },
      cutout: { ...base().cutout, enabled: true, outline: 0, glow: 28, glowColor: accent(b, 2, '#FFFFFF'), scale: 1.1, dx: -0.2, dy: 0.05 },
      layers: [textLayer({ text: breakHeadline(h, 3), x: 0.95, y: 0.5, align: 'right', size: 100, color: '#FFFFFF', outline: 0, shadow: 18, font: font(b) })],
    }),
  },
  {
    id: 'pointer',
    label: 'Pfeil & Kreis',
    build: (h, b) => ({
      ...base(),
      layers: [
        shapeLayer('circle', { x: 0.68, y: 0.5, w: 0.26, h: 0.44, color: accent(b, 1, '#FF2D2D'), thickness: 14, fill: false }),
        shapeLayer('arrow', { x: 0.4, y: 0.62, w: 0.2, h: 0.14, rotate: -18, color: accent(b, 1, '#FF2D2D') }),
        textLayer({ text: breakHeadline(h), x: 0.05, y: 0.2, align: 'left', size: 96, color: accent(b), font: font(b) }),
      ],
    }),
  },
  {
    id: 'clean',
    label: 'Schlicht',
    build: (h, b) => ({
      ...base(),
      background: { ...base().background, mode: 'frame', dim: 0.15 },
      layers: [textLayer({ text: h, x: 0.5, y: 0.85, size: 72, weight: 700, uppercase: false, outline: 0, shadow: 0, color: '#FFFFFF', box: accent(b, 0, '#111111'), font: font(b) })],
    }),
  },
];

/** Colours that work on most thumbnails, offered next to the brand colours. */
export const BASE_COLORS = ['#FFFFFF', '#000000', '#FFD400', '#FF2D2D', '#00E5FF', '#22C55E', '#FF7A00', '#A855F7'];

/** Hex colours found in asset tags (e.g. a logo tagged `#e30613`) – the team's brand colours. */
export function brandColorsFromTags(tags: string[]): string[] {
  const out: string[] = [];
  for (const t of tags) {
    const m = /^#?([0-9a-f]{6})$/i.exec(t.trim());
    if (m) out.push(`#${m[1]!.toUpperCase()}`);
  }
  return [...new Set(out)];
}
