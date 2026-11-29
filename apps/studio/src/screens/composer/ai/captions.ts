/**
 * Pure helpers of the caption generator: prompt content, YouTube chapters, platform limits and applying a
 * suggestion to the composer draft.
 */
import { TEXT_LIMIT, TITLE_LIMIT } from '../../../lib/constants';
import type { Chapter, PlatformCaption, TimedText } from '../../../lib/engine';
import type { Platform } from '../../../lib/hub';
import { enabledTargets, type Draft } from '../draft';
import { plainText } from './transcript';

/** YouTube needs at least three chapters, the first at 0:00, each at least 10 s long. */
export const MIN_CHAPTERS = 3;
export const MIN_CHAPTER_GAP_MS = 10_000;

export const PLATFORM_HASHTAGS: Record<Platform, number> = { youtube: 15, tiktok: 10, instagram: 30 };

/** What the model gets as "content": title, current text and the spoken words. */
export function captionContent({ title, description, segments }: { title: string; description: string; segments: TimedText[] | null }): string {
  const parts: string[] = [];
  if (title.trim()) parts.push(`Titel: ${title.trim()}`);
  if (description.trim()) parts.push(`Bisheriger Text: ${description.trim()}`);
  if (segments?.length) parts.push(`Gesprochener Text im Video:\n${plainText(segments)}`);
  return parts.join('\n\n');
}

/** `m:ss` / `h:mm:ss` as YouTube expects it in descriptions (first chapter "0:00"). */
export function chapterStamp(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const ss = String(s).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${String(m).padStart(2, '0')}:${ss}`;
}

/** Keeps chapters YouTube accepts: sorted, first at 0, ≥ 10 s apart, inside the video, non-empty titles. */
export function cleanChapters(chapters: Chapter[], durationMs: number | null): Chapter[] {
  const sorted = [...chapters]
    .map((c) => ({ start_ms: Math.max(0, Math.round(c.start_ms)), title: c.title.replace(/\s+/g, ' ').trim().slice(0, 100) }))
    .filter((c) => c.title && (durationMs === null || c.start_ms < durationMs - MIN_CHAPTER_GAP_MS))
    .sort((a, b) => a.start_ms - b.start_ms);
  const out: Chapter[] = [];
  for (const c of sorted) {
    const prev = out[out.length - 1];
    if (!prev) out.push({ ...c, start_ms: 0 });
    else if (c.start_ms - prev.start_ms >= MIN_CHAPTER_GAP_MS) out.push(c);
  }
  return out;
}

export function chaptersBlock(chapters: Chapter[]): string {
  return chapters.map((c) => `${chapterStamp(c.start_ms)} ${c.title}`).join('\n');
}

/** Text with hashtags, as it will be posted. */
export function fullText(c: Pick<PlatformCaption, 'text' | 'hashtags'>): string {
  const tags = c.hashtags.filter(Boolean).join(' ');
  return [c.text.trim(), tags].filter(Boolean).join('\n\n');
}

/**
 * YouTube description: text, chapter list (only when valid) and hashtags. Chapters are dropped again if
 * they would push the description over the limit.
 */
export function youtubeDescription(c: Pick<PlatformCaption, 'text' | 'hashtags'>, chapters: Chapter[] | null): string {
  const base = fullText(c);
  if (!chapters || chapters.length < MIN_CHAPTERS) return base;
  const withChapters = [c.text.trim(), `Kapitel\n${chaptersBlock(chapters)}`, c.hashtags.join(' ')].filter(Boolean).join('\n\n');
  return withChapters.length <= TEXT_LIMIT.youtube ? withChapters : base;
}

export type LimitInfo = { length: number; limit: number; over: boolean };

export function limitInfo(platform: Platform, text: string): LimitInfo {
  const limit = TEXT_LIMIT[platform];
  return { length: text.length, limit, over: text.length > limit };
}

export function titleOk(title: string): boolean {
  return title.trim().length > 0 && title.length <= TITLE_LIMIT && !/[<>]/.test(title);
}

/** Platforms the generator writes for: those of the selected channels, else all three. */
export function draftPlatforms(draft: Draft): Platform[] {
  const used = new Set(enabledTargets(draft).map((t) => t.channel.platform));
  const order: Platform[] = ['youtube', 'tiktok', 'instagram'];
  return used.size > 0 ? order.filter((p) => used.has(p)) : order;
}

/** Puts a suggested title into the draft (the shared title is the YouTube title). */
export function applyTitle(draft: Draft, title: string): Draft {
  return { ...draft, title: title.slice(0, TITLE_LIMIT) };
}

/**
 * Puts a text into the draft. `shared` replaces the text all channels get; otherwise the text goes to every
 * channel of the platform and switches on "Text pro Plattform anpassen" (other channels keep the shared text).
 */
export function applyText(draft: Draft, platform: Platform, text: string, shared: boolean): Draft {
  if (shared) {
    if (!draft.perPlatformText) return { ...draft, description: text };
    // Per-platform mode: the shared text is only the fallback, so set it for every channel.
    const targets = Object.fromEntries(Object.entries(draft.targets).map(([id, t]) => [id, { ...t, options: { ...t.options, description: text } }]));
    return { ...draft, description: text, targets };
  }
  const targets = Object.fromEntries(
    Object.entries(draft.targets).map(([id, t]) => {
      const current = (t.options as { description?: string }).description;
      if (t.channel.platform === platform) return [id, { ...t, options: { ...t.options, description: text } }];
      // Turning per-platform text on: the others keep what they had.
      if (!draft.perPlatformText || typeof current !== 'string') return [id, { ...t, options: { ...t.options, description: current ?? draft.description } }];
      return [id, t];
    }),
  );
  return { ...draft, perPlatformText: true, targets };
}
