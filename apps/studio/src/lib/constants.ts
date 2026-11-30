import type { BadgeTone } from '@fanout/ui/components/badge';
import { formatList } from './format';
import type {
  InstagramOptions,
  Platform,
  PostStatus,
  TargetOptions,
  TargetStatus,
  TikTokOptions,
  YouTubeOptions,
  YouTubePrivacy,
} from './hub';

export const POST_STATUS: Record<PostStatus, { label: string; tone: BadgeTone }> = {
  draft: { label: 'Entwurf', tone: 'muted' },
  in_review: { label: 'Zur Freigabe', tone: 'warning' },
  approved: { label: 'Freigegeben', tone: 'success' },
  scheduled: { label: 'Geplant', tone: 'accent' },
  publishing: { label: 'Wird veröffentlicht', tone: 'accent' },
  published: { label: 'Live', tone: 'success' },
  partially_failed: { label: 'Teilfehler', tone: 'danger' },
  failed: { label: 'Fehler', tone: 'danger' },
};

export const TARGET_STATUS: Record<TargetStatus, { label: string; tone: BadgeTone }> = {
  pending: { label: 'Wartet', tone: 'muted' },
  scheduled: { label: 'Geplant', tone: 'accent' },
  uploading: { label: 'Lädt hoch', tone: 'accent' },
  processing: { label: 'Wird verarbeitet', tone: 'accent' },
  manual: { label: 'Von Hand posten', tone: 'warning' },
  published: { label: 'Live', tone: 'success' },
  failed: { label: 'Fehlgeschlagen', tone: 'danger' },
};

/** Caption limits per platform (characters). */
export const TEXT_LIMIT: Record<Platform, number> = { youtube: 5000, tiktok: 2200, instagram: 2200 };
export const TITLE_LIMIT = 100;
export const INSTAGRAM_MAX_HASHTAGS = 30;
export const INSTAGRAM_MAX_COLLABORATORS = 3;
export const YOUTUBE_TAGS_LIMIT = 500;
export const YOUTUBE_SHORT_MAX_MS = 3 * 60 * 1000;
export const INSTAGRAM_REEL_MAX_MS = 15 * 60 * 1000;
export const INSTAGRAM_STORY_MAX_MS = 60 * 1000;

/** Short platform marks for dense places (calendar chips, KPI breakdowns). */
export const PLATFORM_ABBR: Record<Platform, string> = { youtube: 'YT', tiktok: 'TT', instagram: 'IG' };

/** YouTube video categories (snippet.categoryId) as shown in YouTube Studio for Germany. */
export const YOUTUBE_CATEGORIES: { id: string; label: string }[] = [
  { id: '1', label: 'Filme & Animationen' },
  { id: '2', label: 'Autos & Fahrzeuge' },
  { id: '10', label: 'Musik' },
  { id: '15', label: 'Haustiere & Tiere' },
  { id: '17', label: 'Sport' },
  { id: '19', label: 'Reisen & Events' },
  { id: '20', label: 'Gaming' },
  { id: '22', label: 'Menschen & Blogs' },
  { id: '23', label: 'Comedy' },
  { id: '24', label: 'Unterhaltung' },
  { id: '25', label: 'Nachrichten & Politik' },
  { id: '26', label: 'Praktische Tipps & Styling' },
  { id: '27', label: 'Bildung' },
  { id: '28', label: 'Wissenschaft & Technik' },
  { id: '29', label: 'Soziales Engagement' },
];

/** YouTube traffic source codes in German (unknown codes are shown as they come). */
export const YOUTUBE_TRAFFIC_SOURCES: Record<string, string> = {
  ADVERTISING: 'Werbung',
  ANNOTATION: 'Anmerkungen',
  CAMPAIGN_CARD: 'Kampagnenkarten',
  END_SCREEN: 'Abspann',
  EXT_URL: 'Externe Websites',
  HASHTAGS: 'Hashtag-Seiten',
  LIVE_REDIRECT: 'Livestream-Weiterleitung',
  NO_LINK_EMBEDDED: 'Eingebettet',
  NO_LINK_OTHER: 'Direkt oder unbekannt',
  NOTIFICATION: 'Benachrichtigungen',
  PLAYLIST: 'Playlists',
  PRODUCT_PAGE: 'Produktseiten',
  PROMOTED: 'Beworbene Inhalte',
  RELATED_VIDEO: 'Vorgeschlagene Videos',
  SHORTS: 'Shorts-Feed',
  SHORTS_CONTENT_LINKS: 'Links in Shorts',
  SOUND_PAGE: 'Sound-Seiten',
  SUBSCRIBER: 'Abo-Feed',
  VIDEO_REMIXES: 'Remixe',
  YT_CHANNEL: 'Kanalseiten',
  YT_OTHER_PAGE: 'Andere YouTube-Seiten',
  YT_PLAYLIST_PAGE: 'Playlist-Seiten',
  YT_SEARCH: 'YouTube-Suche',
};

export const LANGUAGES: { code: string; label: string }[] = [
  { code: 'de', label: 'Deutsch' },
  { code: 'en', label: 'Englisch' },
  { code: 'fr', label: 'Französisch' },
  { code: 'es', label: 'Spanisch' },
  { code: 'it', label: 'Italienisch' },
  { code: 'nl', label: 'Niederländisch' },
  { code: 'pl', label: 'Polnisch' },
  { code: 'tr', label: 'Türkisch' },
  { code: 'pt', label: 'Portugiesisch' },
  { code: 'da', label: 'Dänisch' },
  { code: 'sv', label: 'Schwedisch' },
];

export const YOUTUBE_PRIVACY: { value: YouTubePrivacy; label: string }[] = [
  { value: 'public', label: 'Öffentlich' },
  { value: 'unlisted', label: 'Nicht gelistet' },
  { value: 'private', label: 'Privat' },
];

export const TIKTOK_PRIVACY_LABELS: Record<string, string> = {
  PUBLIC_TO_EVERYONE: 'Öffentlich',
  MUTUAL_FOLLOW_FRIENDS: 'Freunde',
  FOLLOWER_OF_CREATOR: 'Follower',
  SELF_ONLY: 'Nur ich',
};

export function defaultOptions(platform: Platform): TargetOptions {
  switch (platform) {
    case 'youtube':
      return {
        privacy: 'public',
        category_id: '22',
        playlist_id: null,
        tags: [],
        language: 'de',
        made_for_kids: false,
        notify_subscribers: true,
        embeddable: true,
        public_stats_viewable: true,
        license: 'youtube',
        paid_product_placement: false,
        contains_synthetic_media: false,
        captions: [],
      } satisfies YouTubeOptions;
    case 'tiktok':
      return {
        privacy_level: '',
        disable_comment: false,
        disable_duet: false,
        disable_stitch: false,
        brand_content_toggle: false,
        brand_organic_toggle: false,
        is_aigc: false,
      } satisfies TikTokOptions;
    case 'instagram':
      return {
        media_type: 'REELS',
        share_to_feed: true,
        location_id: null,
        collaborators: [],
        user_tags: [],
        audio_name: null,
        trial_reel: false,
        trial_graduation: 'MANUAL',
        is_ai_generated: false,
      } satisfies InstagramOptions;
  }
}

/** Fills missing keys of stored options with defaults (older posts, partial Hub data). */
export function normalizeOptions(platform: Platform, options: Partial<TargetOptions> | null | undefined): TargetOptions {
  return { ...defaultOptions(platform), ...(options ?? {}) } as TargetOptions;
}

export const ASSET_KIND_LABEL: Record<string, string> = {
  audio: 'Musik',
  image: 'Bild',
  video: 'Clip',
  font: 'Font',
  other: 'Datei',
};

export const VIDEO_EXTENSIONS = ['mp4', 'mov', 'm4v', 'webm'];
/** "MP4, MOV, M4V oder WebM" – the supported video formats as shown to users. */
export const VIDEO_FORMATS_LABEL = formatList(VIDEO_EXTENSIONS.map((e) => (e === 'webm' ? 'WebM' : e.toUpperCase())));
export const IMAGE_EXTENSIONS = ['jpg', 'jpeg', 'png', 'webp'];
/** YouTube custom thumbnails: JPEG or PNG up to 50 MB. */
export const COVER_EXTENSIONS = ['jpg', 'jpeg', 'png'];
export const COVER_MAX_BYTES = 50 * 1024 * 1024;
/** YouTube caption files up to 1 MB. */
export const CAPTION_MAX_BYTES = 1024 * 1024;
export const CAPTION_EXTENSIONS = ['vtt', 'srt'];
