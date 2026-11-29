/** Composer form model: conversion from/to the Hub's Post/PostInput and the pre-flight checks. */
import {
  INSTAGRAM_MAX_COLLABORATORS,
  INSTAGRAM_MAX_HASHTAGS,
  INSTAGRAM_REEL_MAX_MS,
  INSTAGRAM_STORY_MAX_MS,
  TEXT_LIMIT,
  TITLE_LIMIT,
  YOUTUBE_SHORT_MAX_MS,
  YOUTUBE_TAGS_LIMIT,
  defaultOptions,
  normalizeOptions,
} from '../../lib/constants';
import { formatDuration } from '../../lib/format';
import type {
  Channel,
  ChannelRef,
  ChannelStatus,
  Cover,
  InstagramOptions,
  Media,
  Platform,
  Post,
  PostInput,
  TargetOptions,
  TikTokCreatorInfo,
  TikTokOptions,
  YouTubeOptions,
} from '../../lib/hub';
import type { MediaItem, PostKind } from '../../lib/hub';
import { cleanFormatOptions, formatChecks } from './formats/rules';

export type ScheduleMode = 'now' | 'shared' | 'per_channel';

export type TargetDraft = {
  channel: ChannelRef & { status?: ChannelStatus };
  enabled: boolean;
  options: TargetOptions;
  /** Per-channel time (RFC 3339) used in "Pro Kanal" mode. */
  scheduledAt: string | null;
};

export type Draft = {
  title: string;
  description: string;
  campaign: string;
  media: Media | null;
  cover: Cover;
  perPlatformText: boolean;
  targets: Record<string, TargetDraft>;
  mode: ScheduleMode;
  sharedAt: string | null;
  /** Post format and its picture/clip list (carousels, photo posts, community posts). */
  kind: PostKind;
  mediaItems: MediaItem[];
  /** Series membership (lib/hub/planning.ts). */
  seriesId: string | null;
  episode: number | null;
};

export function fromPost(post: Post): Draft {
  const targets: Record<string, TargetDraft> = {};
  for (const t of post.targets) {
    targets[t.channel.id] = {
      channel: t.channel,
      enabled: true,
      options: normalizeOptions(t.channel.platform, t.options),
      scheduledAt: t.scheduled_at,
    };
  }
  const perChannel = post.targets.some((t) => t.scheduled_at);
  return {
    title: post.title,
    description: post.description,
    campaign: post.campaign ?? '',
    media: post.media,
    cover: post.cover,
    perPlatformText: post.targets.some((t) => typeof t.options.description === 'string'),
    targets,
    mode: perChannel ? 'per_channel' : post.scheduled_at ? 'shared' : 'now',
    sharedAt: post.scheduled_at,
    kind: post.kind ?? 'video',
    mediaItems: post.media_items ?? [],
    seriesId: post.series_id ?? null,
    episode: post.episode ?? null,
  };
}

export function enabledTargets(draft: Draft): TargetDraft[] {
  return Object.values(draft.targets).filter((t) => t.enabled);
}

function cleanOptions(platform: Platform, options: TargetOptions, perPlatformText: boolean, kind: PostKind): TargetOptions {
  const o: Record<string, unknown> = cleanFormatOptions(platform, { ...options }, kind);
  if (!perPlatformText) delete o.description;
  if (platform === 'youtube') {
    if (!perPlatformText || !String(o.title ?? '').trim()) delete o.title;
    if (!o.playlist_id) o.playlist_id = null;
    if (!o.language) o.language = null;
  }
  if (platform === 'instagram') {
    if (!String(o.location_id ?? '').trim()) o.location_id = null;
    if (!String(o.audio_name ?? '').trim()) o.audio_name = null;
  }
  return o as TargetOptions;
}

/** Post-level time sent to the Hub (shared time, or the earliest per-channel time). */
export function postScheduledAt(draft: Draft): string | null {
  if (draft.mode === 'shared') return draft.sharedAt;
  if (draft.mode === 'per_channel') {
    const times = enabledTargets(draft)
      .map((t) => t.scheduledAt)
      .filter((t): t is string => !!t)
      .sort();
    return times[0] ?? null;
  }
  return null;
}

export function toInput(draft: Draft): PostInput {
  return {
    title: draft.title,
    description: draft.description,
    campaign: draft.campaign.trim() || null,
    media_id: draft.kind === 'video' ? (draft.media?.id ?? null) : null,
    cover: draft.cover,
    scheduled_at: postScheduledAt(draft),
    targets: enabledTargets(draft).map((t) => ({
      channel_id: t.channel.id,
      options: cleanOptions(t.channel.platform, t.options, draft.perPlatformText, draft.kind),
      scheduled_at: draft.mode === 'per_channel' ? t.scheduledAt : null,
    })),
    kind: draft.kind,
    media_items: draft.kind === 'video' ? [] : draft.mediaItems.map((m) => ({ media_id: m.id, alt_text: m.alt_text })),
    series_id: draft.seriesId,
    episode: draft.seriesId ? draft.episode : null,
  };
}

export function sameInput(a: Draft, b: Draft): boolean {
  return JSON.stringify(toInput(a)) === JSON.stringify(toInput(b));
}

/** Caption that a target will actually get. */
export function textFor(draft: Draft, target: TargetDraft): string {
  const override = (target.options as { description?: string }).description;
  return draft.perPlatformText && typeof override === 'string' ? override : draft.description;
}

export function countHashtags(text: string): number {
  return text.match(/(^|\s)#[\p{L}\p{N}_]+/gu)?.length ?? 0;
}

export function youtubeTagsLength(tags: string[]): number {
  // YouTube counts the comma separators and wraps tags containing spaces in quotes.
  return tags.reduce((sum, t) => sum + t.length + (t.includes(' ') ? 2 : 0), 0) + Math.max(0, tags.length - 1);
}

export function newTarget(channel: Channel | ChannelRef): TargetDraft {
  return { channel, enabled: true, options: defaultOptions(channel.platform), scheduledAt: null };
}

// ---------------------------------------------------------------------------------------------------------
// Checks
// ---------------------------------------------------------------------------------------------------------

export type CheckLevel = 'ok' | 'warn' | 'error';
export type Check = { level: CheckLevel; text: string };

export function computeChecks(
  draft: Draft,
  creatorInfo: Record<string, TikTokCreatorInfo | undefined>,
  { schedule = true, now = Date.now() }: { schedule?: boolean; now?: number } = {},
): Check[] {
  const checks: Check[] = [];
  const targets = enabledTargets(draft);
  // Image posts, carousels and community posts have no single video; their checks live in formats/rules.ts.
  const media = draft.kind === 'video' ? draft.media : null;

  if (!media && draft.kind === 'video') checks.push({ level: 'error', text: 'Kein Video – zum Planen wird ein Video benötigt.' });
  checks.push(...formatChecks(draft));
  if (targets.length === 0) checks.push({ level: 'error', text: 'Kein Kanal ausgewählt.' });

  for (const t of targets) {
    if (t.channel.status === 'expired') checks.push({ level: 'error', text: `${t.channel.display_name}: Zugang abgelaufen – im Hub neu verbinden.` });
    else if (t.channel.status === 'expiring') checks.push({ level: 'warn', text: `${t.channel.display_name}: Zugang läuft bald ab.` });
  }

  // Aspect ratio
  if (media?.width && media.height) {
    const ratio = media.width / media.height;
    const vertical = Math.abs(ratio - 9 / 16) < 0.03;
    const landscape = ratio > 1.05;
    if (vertical) checks.push({ level: 'ok', text: 'Seitenverhältnis 9:16 passt für alle drei Plattformen.' });
    else if (landscape) {
      const short = targets.filter((t) => t.channel.platform !== 'youtube');
      checks.push(
        short.length > 0
          ? { level: 'warn', text: 'Querformat: TikTok und Instagram zeigen das Video mit Balken. Für Reels und TikTok ist 9:16 empfohlen.' }
          : { level: 'ok', text: 'Querformat – YouTube veröffentlicht es als normales Video.' },
      );
    } else checks.push({ level: 'warn', text: 'Ungewöhnliches Seitenverhältnis – 9:16 wird für Shorts, Reels und TikTok empfohlen.' });
  } else if (media) {
    checks.push({ level: 'warn', text: 'Auflösung des Videos unbekannt – Seitenverhältnis nicht geprüft.' });
  }

  // Duration
  const duration = media?.duration_ms ?? null;
  if (media && duration === null) checks.push({ level: 'warn', text: 'Dauer des Videos unbekannt – Längenlimits nicht geprüft.' });
  if (duration !== null) {
    const ok: string[] = [];
    for (const t of targets) {
      const p = t.channel.platform;
      if (p === 'youtube') {
        if (duration <= YOUTUBE_SHORT_MAX_MS) ok.push('YouTube Short');
        else checks.push({ level: 'ok', text: `Dauer ${formatDuration(duration)} – auf YouTube ein normales Video, kein Short (≤ 3 min).` });
      } else if (p === 'instagram') {
        const o = t.options as InstagramOptions;
        const max = o.media_type === 'STORIES' ? INSTAGRAM_STORY_MAX_MS : INSTAGRAM_REEL_MAX_MS;
        if (duration > max)
          checks.push({
            level: 'error',
            text: `Dauer ${formatDuration(duration)} – Instagram ${o.media_type === 'STORIES' ? 'Story' : 'Reel'} erlaubt höchstens ${formatDuration(max)}.`,
          });
        else ok.push(o.media_type === 'STORIES' ? 'Story' : 'Reel');
      } else if (p === 'tiktok') {
        const info = creatorInfo[t.channel.id];
        if (!info) checks.push({ level: 'warn', text: `${t.channel.display_name}: maximale TikTok-Länge noch unbekannt.` });
        else if (duration > info.max_video_post_duration_sec * 1000)
          checks.push({
            level: 'error',
            text: `Dauer ${formatDuration(duration)} – dieses TikTok-Konto erlaubt höchstens ${formatDuration(info.max_video_post_duration_sec * 1000)}.`,
          });
        else ok.push('TikTok');
      }
    }
    if (ok.length > 0) checks.push({ level: 'ok', text: `Dauer ${formatDuration(duration)} – ${[...new Set(ok)].join(', ')} ok.` });
  }

  // Texts
  if (!draft.title.trim() && targets.some((t) => t.channel.platform === 'youtube')) checks.push({ level: 'error', text: 'Titel fehlt – YouTube braucht einen Titel.' });
  if (draft.title.length > TITLE_LIMIT) checks.push({ level: 'error', text: `Titel ist länger als ${TITLE_LIMIT} Zeichen.` });
  let textOk = true;
  for (const t of targets) {
    const p = t.channel.platform;
    const text = textFor(draft, t);
    if (text.length > TEXT_LIMIT[p]) {
      textOk = false;
      checks.push({ level: 'error', text: `${t.channel.display_name}: Text hat ${text.length} von höchstens ${TEXT_LIMIT[p]} Zeichen.` });
    }
    if (p === 'instagram') {
      const o = t.options as InstagramOptions;
      const tags = countHashtags(text);
      if (tags > INSTAGRAM_MAX_HASHTAGS) {
        textOk = false;
        checks.push({ level: 'error', text: `${t.channel.display_name}: ${tags} Hashtags – Instagram erlaubt höchstens ${INSTAGRAM_MAX_HASHTAGS}.` });
      }
      if (o.collaborators.length > INSTAGRAM_MAX_COLLABORATORS)
        checks.push({ level: 'error', text: `${t.channel.display_name}: höchstens ${INSTAGRAM_MAX_COLLABORATORS} Collaborators.` });
      if (o.media_type === 'STORIES' && text.trim()) checks.push({ level: 'warn', text: `${t.channel.display_name}: Stories zeigen keine Caption.` });
    }
    if (p === 'youtube') {
      const o = t.options as YouTubeOptions;
      if (youtubeTagsLength(o.tags) > YOUTUBE_TAGS_LIMIT) {
        textOk = false;
        checks.push({ level: 'error', text: `${t.channel.display_name}: Tags zusammen länger als ${YOUTUBE_TAGS_LIMIT} Zeichen.` });
      }
      if (draft.perPlatformText && (o.title?.length ?? 0) > TITLE_LIMIT) {
        textOk = false;
        checks.push({ level: 'error', text: `${t.channel.display_name}: YouTube-Titel länger als ${TITLE_LIMIT} Zeichen.` });
      }
    }
    if (p === 'tiktok') {
      const o = t.options as TikTokOptions;
      const info = creatorInfo[t.channel.id];
      if (!o.privacy_level) checks.push({ level: 'error', text: `${t.channel.display_name}: Sichtbarkeit für TikTok auswählen.` });
      else if (info && !info.privacy_level_options.includes(o.privacy_level))
        checks.push({ level: 'error', text: `${t.channel.display_name}: gewählte Sichtbarkeit ist für dieses Konto nicht verfügbar.` });
      if (o.brand_content_toggle && o.privacy_level === 'SELF_ONLY')
        checks.push({ level: 'error', text: `${t.channel.display_name}: Branded Content kann nicht auf „Nur ich“ gestellt werden.` });
    }
  }
  if (targets.length > 0 && textOk) checks.push({ level: 'ok', text: 'Text und Hashtags innerhalb der Limits.' });
  if (draft.cover?.kind === 'image' && targets.some((t) => t.channel.platform === 'tiktok'))
    checks.push({ level: 'warn', text: 'Eigenes Cover-Bild gilt nicht für TikTok – dort wird der erste Frame verwendet.' });

  // Schedule (only relevant before the post is handed to the Hub)
  if (!schedule) return checks;
  if (draft.mode === 'shared') {
    if (!draft.sharedAt) checks.push({ level: 'error', text: 'Zeitpunkt fehlt – Datum und Uhrzeit angeben.' });
    else if (new Date(draft.sharedAt).getTime() < now) checks.push({ level: 'error', text: 'Der geplante Zeitpunkt liegt in der Vergangenheit.' });
  } else if (draft.mode === 'per_channel') {
    for (const t of targets) {
      if (!t.scheduledAt) checks.push({ level: 'error', text: `${t.channel.display_name}: Zeitpunkt fehlt.` });
      else if (new Date(t.scheduledAt).getTime() < now) checks.push({ level: 'error', text: `${t.channel.display_name}: Zeitpunkt liegt in der Vergangenheit.` });
    }
  }
  return checks;
}

export { defaultOptions };
