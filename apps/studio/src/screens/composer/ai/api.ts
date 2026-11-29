/**
 * Hub endpoints used by the AI tools (docs/api.md): hashtag insights (H2), custom YouTube thumbnails and
 * title/thumbnail A/B tests (H3). Kept here instead of lib/hub.ts so the AI package stays self-contained.
 *
 * Older Hubs answer unknown routes with 404 – `isUnsupported` turns that into "this Hub cannot do it yet" so
 * the UI can hide or explain a feature instead of showing an error.
 */
import { HubError, request, withQuery, type Platform } from '../../../lib/hub';

/** True when the Hub does not know the route (an older Hub without that feature). */
export function isUnsupported(err: unknown): boolean {
  return err instanceof HubError && (err.status === 404 || err.status === 405);
}

// ---------------------------------------------------------------------------------------------------------
// Insights
// ---------------------------------------------------------------------------------------------------------

export type HashtagStat = {
  tag: string;
  uses: number;
  scored_uses: number;
  /** 1.0 = a typical post of the channel; null when no use could be scored yet. */
  score: number | null;
  avg_engagement_rate: number | null;
  total_views: number;
  channels: number;
  last_used_at: string;
};

export type HashtagInsights = { sample_size: number; note: string; tags: HashtagStat[] };

export const insights = {
  hashtags: (query: { channel_id?: string; platform?: Platform; q?: string; limit?: number }) =>
    request<HashtagInsights>('GET', withQuery('/api/insights/hashtags', query)),
};

// ---------------------------------------------------------------------------------------------------------
// Thumbnails
// ---------------------------------------------------------------------------------------------------------

export const thumbnails = {
  /** Sets a custom thumbnail on an uploaded YouTube video (409 while an A/B test runs on it). */
  setYouTube: (postId: string, targetId: string, mediaId: string) =>
    request<null>('POST', `/api/posts/${postId}/targets/${targetId}/thumbnail`, { media_id: mediaId }),
};

// ---------------------------------------------------------------------------------------------------------
// A/B tests
// ---------------------------------------------------------------------------------------------------------

export type AbTestStatus = 'planned' | 'running' | 'finished' | 'cancelled' | 'failed';

export type AbVariant = {
  position: number;
  title: string | null;
  thumbnail_media_id: string | null;
  windows: number;
  hours: number;
  views: number;
  views_per_hour: number | null;
};

export type AbTest = {
  id: string;
  target_id: string;
  post_id: string;
  channel_id: string;
  video_id: string;
  status: AbTestStatus;
  rotation_minutes: number;
  duration_hours: number;
  start_at: string;
  ends_at: string;
  current_variant: number | null;
  winner_variant: number | null;
  clear_winner: boolean | null;
  error: string | null;
  created_at: string;
  finished_at: string | null;
  variants: AbVariant[];
};

export type AbTestInput = {
  target_id: string;
  variants: { title?: string; thumbnail_media_id?: string }[];
  rotation_minutes?: number;
  duration_hours?: number;
  start_at?: string;
};

/** Limits from docs/api.md (validated by the Hub as well). */
export const AB_LIMITS = {
  minVariants: 2,
  maxVariants: 3,
  titleMax: 100,
  rotationMin: 60,
  rotationMax: 10_080,
  rotationDefault: 180,
  durationMin: 2,
  durationMax: 720,
  durationDefault: 168,
  /** Quota units per switch and the Hub's shared daily budget. */
  unitsPerSwitch: 101,
  dailyBudget: 3_000,
} as const;

export const abTests = {
  list: (query: { target_id?: string; post_id?: string }) => request<AbTest[]>('GET', withQuery('/api/ab-tests', query)),
  get: (id: string) => request<AbTest>('GET', `/api/ab-tests/${id}`),
  create: (input: AbTestInput) => request<AbTest>('POST', '/api/ab-tests', input),
  cancel: (id: string) => request<AbTest>('POST', `/api/ab-tests/${id}/cancel`),
};

/** Problems with a planned test, in German (empty = fine). Mirrors the Hub's validation. */
export function abTestProblems(input: { variants: { title?: string; thumbnail_media_id?: string }[]; rotation_minutes: number; duration_hours: number }): string[] {
  const problems: string[] = [];
  const v = input.variants;
  if (v.length < AB_LIMITS.minVariants || v.length > AB_LIMITS.maxVariants) problems.push('Bitte zwei oder drei Varianten anlegen.');
  const withTitle = v.filter((x) => x.title?.trim()).length;
  const withThumb = v.filter((x) => x.thumbnail_media_id).length;
  if (withTitle === 0 && withThumb === 0) problems.push('Jede Variante braucht einen Titel oder ein Thumbnail.');
  if (withTitle > 0 && withTitle < v.length) problems.push('Entweder alle Varianten mit Titel oder keine.');
  if (withThumb > 0 && withThumb < v.length) problems.push('Entweder alle Varianten mit Thumbnail oder keine.');
  for (const x of v) {
    const t = x.title?.trim() ?? '';
    if (t.length > AB_LIMITS.titleMax) problems.push(`Titel höchstens ${AB_LIMITS.titleMax} Zeichen.`);
    if (/[<>]/.test(t)) problems.push('Titel dürfen keine spitzen Klammern enthalten.');
  }
  const titles = v.map((x) => x.title?.trim().toLowerCase() ?? '').filter(Boolean);
  if (new Set(titles).size < titles.length) problems.push('Zwei Varianten haben denselben Titel.');
  if (input.rotation_minutes < AB_LIMITS.rotationMin || input.rotation_minutes > AB_LIMITS.rotationMax) problems.push('Wechsel-Abstand zwischen 1 Stunde und 7 Tagen wählen.');
  if (input.duration_hours < AB_LIMITS.durationMin || input.duration_hours > AB_LIMITS.durationMax) problems.push('Laufzeit zwischen 2 Stunden und 30 Tagen wählen.');
  // Each variant needs at least two windows.
  if (input.duration_hours * 60 < input.rotation_minutes * v.length * 2) problems.push('Die Laufzeit ist zu kurz: jede Variante muss mindestens zweimal an der Reihe sein.');
  return [...new Set(problems)];
}

/** Rough quota estimate of a test (switches × units), for the hint in the form. */
export function abTestUnits(rotationMinutes: number, durationHours: number): { total: number; perDay: number } {
  const switches = Math.ceil((durationHours * 60) / Math.max(1, rotationMinutes)) + 1;
  return { total: switches * AB_LIMITS.unitsPerSwitch, perDay: Math.round(((24 * 60) / Math.max(1, rotationMinutes)) * AB_LIMITS.unitsPerSwitch) };
}
