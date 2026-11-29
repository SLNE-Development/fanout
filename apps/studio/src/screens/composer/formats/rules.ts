/**
 * Platform rules for image posts, carousels and YouTube community posts (mirrors the Hub's scheduling checks in
 * docs/api.md, so problems show up before "Planen"), plus option clean-up per post format.
 */
import { formatBytes } from '@fanout/ui/format';
import type { InstagramOptions, MediaItem, Platform, PostKind, TikTokOptions, YouTubeOptions } from '../../../lib/hub';
import type { Check, Draft, TargetDraft } from '../draft';

export const KIND_LABEL: Record<PostKind, string> = {
  video: 'Video',
  gallery: 'Bild / Karussell',
  youtube_community: 'YouTube-Community-Beitrag',
};

export const MAX_ITEMS = 35;
export const INSTAGRAM_MAX_ITEMS = 20;
export const TIKTOK_MAX_PHOTOS = 35;
export const COMMUNITY_MAX_IMAGES = 10;
export const POLL_MIN = 2;
export const POLL_MAX = 5;
export const POLL_OPTION_MAX = 65;
export const TIKTOK_PHOTO_TITLE_MAX = 90;
export const FIRST_COMMENT_MAX: Partial<Record<Platform, number>> = { youtube: 10_000, instagram: 2_200 };

const MB = 1024 * 1024;

export const isImage = (m: Pick<MediaItem, 'content_type'>) => m.content_type.startsWith('image/');
export const isVideo = (m: Pick<MediaItem, 'content_type'>) => m.content_type.startsWith('video/');

/** Which platforms can take a post of this format. */
export function platformSupports(platform: Platform, kind: PostKind): boolean {
  if (kind === 'video') return true;
  if (kind === 'youtube_community') return platform === 'youtube';
  return platform !== 'youtube';
}

/** Option fields that only make sense for one format are dropped; empty first comments become null. */
export function cleanFormatOptions(platform: Platform, o: Record<string, unknown>, kind: PostKind): Record<string, unknown> {
  if (platform === 'tiktok') {
    // TikTok has no comment API – the Hub refuses a first comment there.
    delete o.first_comment;
    if (kind !== 'gallery') {
      delete o.title;
      delete o.auto_add_music;
      delete o.photo_cover_index;
    } else if (!String(o.title ?? '').trim()) o.title = null;
  } else if ('first_comment' in o) {
    const text = String(o.first_comment ?? '').trim();
    if (text) o.first_comment = text;
    else delete o.first_comment;
  }
  if (platform === 'youtube') {
    const poll = ((o.poll_options as string[] | undefined) ?? []).map((x) => x.trim()).filter(Boolean);
    if (kind === 'youtube_community' && poll.length > 0) o.poll_options = poll;
    else delete o.poll_options;
  }
  if (platform === 'instagram') {
    if (kind === 'gallery' && o.media_type === 'REELS') o.media_type = 'FEED';
    if (kind === 'video' && o.media_type === 'FEED') o.media_type = 'REELS';
  }
  return o;
}

/** Instagram format of a target for a new post format (switching between video and pictures). */
export function adaptOptions(target: TargetDraft, kind: PostKind): TargetDraft {
  if (target.channel.platform !== 'instagram') return target;
  const o = target.options as InstagramOptions;
  const media_type = kind === 'gallery' ? (o.media_type === 'STORIES' ? 'STORIES' : 'FEED') : o.media_type === 'FEED' ? 'REELS' : o.media_type;
  return { ...target, options: { ...o, media_type } };
}

function label(t: TargetDraft) {
  return t.channel.display_name;
}

function instagramChecks(t: TargetDraft, items: MediaItem[]): Check[] {
  const out: Check[] = [];
  const o = t.options as InstagramOptions;
  const name = label(t);
  if (items.length === 1 && isVideo(items[0]!)) {
    out.push({ level: 'error', text: `${name}: ein einzelnes Video bitte als Format „Video“ posten.` });
    return out;
  }
  if (items.length > INSTAGRAM_MAX_ITEMS) out.push({ level: 'error', text: `${name}: Instagram erlaubt höchstens ${INSTAGRAM_MAX_ITEMS} Bilder oder Clips im Karussell.` });
  if (o.media_type === 'STORIES' && items.length > 1) out.push({ level: 'error', text: `${name}: eine Story kann nur ein Bild zeigen – für mehrere „Feed“ wählen.` });
  for (const [i, m] of items.entries()) {
    if (!isImage(m)) continue;
    if (m.content_type !== 'image/jpeg') out.push({ level: 'error', text: `${name}: Bild ${i + 1} ist kein JPEG – Instagram nimmt nur JPEG-Bilder.` });
    if (m.size > 8 * MB) out.push({ level: 'error', text: `${name}: Bild ${i + 1} ist ${formatBytes(m.size)} groß – höchstens 8 MB.` });
    if (o.media_type !== 'STORIES' && m.width && m.height) {
      const r = m.width / m.height;
      if (r < 0.8 - 0.005 || r > 1.91 + 0.005) out.push({ level: 'error', text: `${name}: Bild ${i + 1} hat ein Seitenverhältnis außerhalb von 4:5 bis 1,91:1.` });
    }
  }
  if (items.length > 1) out.push({ level: 'ok', text: `${name}: Karussell mit ${items.length} Einträgen – Instagram schneidet alle auf das Format des ersten zu.` });
  return out;
}

function tiktokChecks(t: TargetDraft, items: MediaItem[]): Check[] {
  const out: Check[] = [];
  const o = t.options as TikTokOptions;
  const name = label(t);
  if (items.some(isVideo)) out.push({ level: 'error', text: `${name}: TikTok-Fotobeiträge können keine Clips enthalten.` });
  if (items.length > TIKTOK_MAX_PHOTOS) out.push({ level: 'error', text: `${name}: höchstens ${TIKTOK_MAX_PHOTOS} Fotos.` });
  for (const [i, m] of items.entries()) {
    if (!isImage(m)) continue;
    if (m.content_type !== 'image/jpeg' && m.content_type !== 'image/webp') out.push({ level: 'error', text: `${name}: Foto ${i + 1} muss JPEG oder WebP sein.` });
    if (m.size > 20 * MB) out.push({ level: 'error', text: `${name}: Foto ${i + 1} ist größer als 20 MB.` });
    if (m.width && m.height && (Math.min(m.width, m.height) > 1080 || Math.max(m.width, m.height) > 1920))
      out.push({ level: 'error', text: `${name}: Foto ${i + 1} ist größer als 1080 × 1920 Pixel.` });
  }
  if ((o.title ?? '').length > TIKTOK_PHOTO_TITLE_MAX) out.push({ level: 'error', text: `${name}: Titel des Fotobeitrags ist länger als ${TIKTOK_PHOTO_TITLE_MAX} Zeichen.` });
  if ((o.photo_cover_index ?? 0) >= items.length && items.length > 0) out.push({ level: 'warn', text: `${name}: gewähltes Titelbild gibt es nicht mehr – das erste wird genommen.` });
  return out;
}

function communityChecks(draft: Draft, t: TargetDraft): Check[] {
  const out: Check[] = [];
  const o = t.options as YouTubeOptions;
  const poll = (o.poll_options ?? []).map((x) => x.trim()).filter(Boolean);
  const images = draft.mediaItems;
  if (images.some((m) => !isImage(m))) out.push({ level: 'error', text: 'Community-Beiträge können nur Bilder enthalten, keine Clips.' });
  if (images.length > COMMUNITY_MAX_IMAGES) out.push({ level: 'error', text: `Höchstens ${COMMUNITY_MAX_IMAGES} Bilder pro Community-Beitrag.` });
  if (images.some((m) => m.size > 16 * MB)) out.push({ level: 'error', text: 'Bilder für Community-Beiträge dürfen höchstens 16 MB groß sein.' });
  if (poll.length > 0 && images.length > 0) out.push({ level: 'error', text: 'Umfrage und Bilder gehen nicht zusammen – eins von beiden entfernen.' });
  if (poll.length > 0 && (poll.length < POLL_MIN || poll.length > POLL_MAX)) out.push({ level: 'error', text: `Eine Umfrage braucht ${POLL_MIN} bis ${POLL_MAX} Antworten.` });
  if (poll.some((x) => x.length > POLL_OPTION_MAX)) out.push({ level: 'error', text: `Umfrage-Antworten dürfen höchstens ${POLL_OPTION_MAX} Zeichen haben.` });
  if (!draft.description.trim() && images.length === 0 && poll.length === 0) out.push({ level: 'error', text: 'Der Community-Beitrag ist leer – Text, Bilder oder eine Umfrage hinzufügen.' });
  out.push({ level: 'warn', text: `${label(t)}: YouTube erlaubt das automatische Posten nicht. Zum Termin erscheint eine Aufgabe unter „Zu erledigen“.` });
  return out;
}

/** Checks for the chosen post format (beyond the video checks in draft.ts). */
export function formatChecks(draft: Draft): Check[] {
  const out: Check[] = [];
  const targets = Object.values(draft.targets).filter((t) => t.enabled);
  for (const t of targets) {
    if (!platformSupports(t.channel.platform, draft.kind))
      out.push({
        level: 'error',
        text:
          draft.kind === 'gallery'
            ? `${label(t)}: YouTube nimmt keine Bilder oder Karussells – dafür „YouTube-Community-Beitrag“ wählen oder den Kanal abwählen.`
            : `${label(t)}: Community-Beiträge gibt es nur auf YouTube – Kanal abwählen.`,
      });
    const limit = FIRST_COMMENT_MAX[t.channel.platform];
    const first = (t.options as { first_comment?: string | null }).first_comment ?? '';
    if (limit && first.length > limit) out.push({ level: 'error', text: `${label(t)}: erster Kommentar ist länger als ${limit.toLocaleString('de-DE')} Zeichen.` });
  }
  if (draft.kind === 'gallery') {
    const items = draft.mediaItems;
    if (items.length === 0) out.push({ level: 'error', text: 'Noch keine Bilder oder Clips – mindestens eins hinzufügen.' });
    if (items.length > MAX_ITEMS) out.push({ level: 'error', text: `Höchstens ${MAX_ITEMS} Einträge pro Post.` });
    for (const t of targets) {
      if (t.channel.platform === 'instagram' && items.length > 0) out.push(...instagramChecks(t, items));
      if (t.channel.platform === 'tiktok' && items.length > 0) out.push(...tiktokChecks(t, items));
    }
  }
  if (draft.kind === 'youtube_community') {
    for (const t of targets) if (t.channel.platform === 'youtube') out.push(...communityChecks(draft, t));
  }
  return out;
}
