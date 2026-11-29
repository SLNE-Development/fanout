/** Hashtag helpers of the picker: reading, adding and removing tags in a caption, platform limits. */
import type { Platform } from '../../../lib/hub';
import type { Draft } from '../draft';

const TAG_RE = /(^|\s)(#[\p{L}\p{N}_]+)/gu;

export function normalizeTag(raw: string): string | null {
  const body = raw.trim().replace(/^#+/, '').replace(/[^\p{L}\p{N}_]/gu, '');
  return body ? `#${body}` : null;
}

/** Hashtags in a text, lower-cased, in order, without duplicates. */
export function tagsIn(text: string): string[] {
  return [...new Set([...text.matchAll(TAG_RE)].map((m) => m[2]!.toLowerCase()))];
}

/** Appends tags that are missing to the trailing hashtag line (or a new paragraph). */
export function addTags(text: string, tags: string[]): string {
  const present = new Set(tagsIn(text));
  const missing = tags.map(normalizeTag).filter((t): t is string => !!t && !present.has(t.toLowerCase()));
  if (missing.length === 0) return text;
  const trimmed = text.replace(/\s+$/, '');
  if (!trimmed) return missing.join(' ');
  const lastLine = trimmed.split('\n').pop() ?? '';
  return /^(#[\p{L}\p{N}_]+\s*)+$/u.test(lastLine.trim()) ? `${trimmed} ${missing.join(' ')}` : `${trimmed}\n\n${missing.join(' ')}`;
}

export function removeTag(text: string, tag: string): string {
  const lower = tag.toLowerCase();
  return text
    .split('\n')
    .map((line) =>
      line
        .split(/(\s+)/)
        .filter((part) => part.toLowerCase() !== lower)
        .join('')
        .replace(/[ \t]{2,}/g, ' ')
        .trimEnd(),
    )
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trimEnd();
}

/**
 * Per-platform hashtag guidance: Instagram rejects more than 30; YouTube ignores *all* hashtags of a video
 * with more than 15; TikTok has no fixed number, but a handful works best and every tag counts towards the
 * 2,200 characters.
 */
export const HASHTAG_LIMITS: Record<Platform, { max: number; hard: boolean; text: string }> = {
  instagram: { max: 30, hard: true, text: 'Instagram erlaubt höchstens 30 Hashtags – mit mehr wird der Beitrag abgelehnt.' },
  youtube: { max: 15, hard: false, text: 'Bei mehr als 15 Hashtags ignoriert YouTube alle Hashtags des Videos.' },
  tiktok: { max: 10, hard: false, text: 'Bei TikTok wirken wenige, passende Hashtags besser – mehr als 10 bringen meist nichts.' },
};

export function hashtagWarnings(platforms: Platform[], count: number): { platform: Platform; hard: boolean; text: string }[] {
  return platforms.filter((p) => count > HASHTAG_LIMITS[p].max).map((p) => ({ platform: p, hard: HASHTAG_LIMITS[p].hard, text: HASHTAG_LIMITS[p].text }));
}

/** Which text the picker edits: the shared one, or the text of one platform (per-platform mode). */
export type TagTarget = 'shared' | Platform;

export function textOf(draft: Draft, target: TagTarget): string {
  if (target === 'shared') return draft.description;
  const t = Object.values(draft.targets).find((x) => x.enabled && x.channel.platform === target);
  const own = (t?.options as { description?: string } | undefined)?.description;
  return typeof own === 'string' ? own : draft.description;
}

export function editText(draft: Draft, target: TagTarget, fn: (text: string) => string): Draft {
  if (target === 'shared') return { ...draft, description: fn(draft.description) };
  const targets = Object.fromEntries(
    Object.entries(draft.targets).map(([id, t]) => {
      if (t.channel.platform !== target) return [id, t];
      const own = (t.options as { description?: string }).description;
      return [id, { ...t, options: { ...t.options, description: fn(typeof own === 'string' ? own : draft.description) } }];
    }),
  );
  return { ...draft, targets };
}
