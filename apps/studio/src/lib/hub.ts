/**
 * Typed client for the Fanout Hub API (docs/api.md). All traffic goes through the Rust side (`invoke`), which
 * adds the bearer token – the token never reaches JavaScript.
 */
import { invoke } from '@tauri-apps/api/core';
import type { Project } from './project';

// ---------------------------------------------------------------------------------------------------------
// Shared shapes
// ---------------------------------------------------------------------------------------------------------

export type Platform = 'youtube' | 'tiktok' | 'instagram';
export const PLATFORMS: Platform[] = ['youtube', 'tiktok', 'instagram'];

export type UserRef = { id: string; name: string; email: string };
export type ChannelRef = { id: string; platform: Platform; display_name: string };
export type ChannelStatus = 'connected' | 'expiring' | 'expired';
export type Channel = ChannelRef & { status: ChannelStatus };

export type Me = {
  id: string;
  email: string;
  name: string;
  permissions: string[];
  channel_permissions: Record<string, string[]>;
};

export type Media = {
  id: string;
  filename: string;
  content_type: string;
  size: number;
  duration_ms: number | null;
  width: number | null;
  height: number | null;
  created_at: string;
};

// ---------------------------------------------------------------------------------------------------------
// Posts
// ---------------------------------------------------------------------------------------------------------

export type PostStatus = 'draft' | 'in_review' | 'approved' | 'scheduled' | 'publishing' | 'published' | 'partially_failed' | 'failed';
/** `manual`: waits for a person to post it by hand (YouTube community post, see lib/hub/community.ts). */
export type TargetStatus = 'pending' | 'scheduled' | 'uploading' | 'processing' | 'manual' | 'published' | 'failed';
/** `video`: one video. `gallery`: images and/or clips (carousel, photo post). `youtube_community`: text, images or a poll. */
export type PostKind = 'video' | 'gallery' | 'youtube_community';
export type YouTubePrivacy = 'private' | 'unlisted' | 'public';

export type YouTubeCaption = { media_id: string; language: string; name: string };

export type YouTubeOptions = {
  description?: string;
  title?: string;
  privacy: YouTubePrivacy;
  category_id: string;
  playlist_id?: string | null;
  tags: string[];
  language?: string | null;
  made_for_kids: boolean;
  notify_subscribers: boolean;
  embeddable: boolean;
  public_stats_viewable: boolean;
  license: 'youtube' | 'creativeCommon';
  paid_product_placement: boolean;
  contains_synthetic_media: boolean;
  captions: YouTubeCaption[];
  /** Posted as the channel right after publishing. */
  first_comment?: string | null;
  /** Community posts only: 2–5 answers; not together with images. */
  poll_options?: string[];
};

export type TikTokOptions = {
  description?: string;
  privacy_level: string;
  disable_comment: boolean;
  disable_duet: boolean;
  disable_stitch: boolean;
  brand_content_toggle: boolean;
  brand_organic_toggle: boolean;
  is_aigc: boolean;
  /** Photo posts only. */
  title?: string | null;
  auto_add_music?: boolean;
  photo_cover_index?: number;
};

export type InstagramOptions = {
  description?: string;
  /** Video: REELS/STORIES; images and carousels: FEED or STORIES (one image). */
  media_type: 'REELS' | 'STORIES' | 'FEED';
  share_to_feed: boolean;
  location_id?: string | null;
  collaborators: string[];
  user_tags: string[];
  audio_name?: string | null;
  trial_reel: boolean;
  /** How a trial reel is shared with followers afterwards (only with `trial_reel`). */
  trial_graduation: 'MANUAL' | 'SS_PERFORMANCE';
  is_ai_generated: boolean;
  first_comment?: string | null;
};

export type TargetOptions = YouTubeOptions | TikTokOptions | InstagramOptions;

export type Target = {
  id: string;
  channel: ChannelRef;
  options: TargetOptions;
  scheduled_at: string | null;
  status: TargetStatus;
  remote_id: string | null;
  remote_url: string | null;
  error: string | null;
  published_at: string | null;
  /**
   * Id of the target's own file (platform encoding); null = it publishes the post's video. Only on Hubs with
   * per-target media (absent on older Hubs).
   */
  media_id?: string | null;
  /** The file this target publishes: its own file, else the post's video. Only on Hubs with per-target media. */
  media?: Media | null;
  /** Result of the automatic first comment; null when none was asked for. */
  first_comment?: FirstCommentState | null;
};

export type FirstCommentState = { status: 'pending' | 'done' | 'failed'; comment_id?: string; error?: string; at?: string };
export type MediaItem = Media & { alt_text: string };

export type Cover = { kind: 'frame'; time_ms: number } | { kind: 'image'; media_id: string } | null;

export type Post = {
  /**
   * Edit decision list of the editor (`posts.project`, see lib/project.ts). `undefined` = this Hub does not
   * store projects yet (the Studio then keeps it in a local cache, see screens/composer/editor/persistence.ts).
   */
  project?: Project | null;
  id: string;
  title: string;
  description: string;
  campaign: string | null;
  status: PostStatus;
  media: Media | null;
  cover: Cover;
  scheduled_at: string | null;
  created_by: UserRef;
  approved_by: UserRef | null;
  created_at: string;
  updated_at: string;
  targets: Target[];
  /** Fields of newer Hubs (platform formats, series, review comments); absent on older ones. */
  kind?: PostKind;
  media_items?: MediaItem[];
  series_id?: string | null;
  episode?: number | null;
  comment_count?: number;
  open_comment_count?: number;
};

export type TargetInput = {
  channel_id: string;
  options: TargetOptions;
  scheduled_at?: string | null;
  /** Rendered file for this target only (platform encoding); ignored by Hubs without per-target media. */
  media_id?: string | null;
};

export type PostInput = {
  title: string;
  description: string;
  campaign?: string | null;
  media_id?: string | null;
  cover?: Cover;
  scheduled_at?: string | null;
  targets: TargetInput[];
  /** Editor project; Hubs that do not know the field ignore it. */
  project?: Project | null;
  kind?: PostKind;
  /** Replaces all entries. */
  media_items?: { media_id: string; alt_text?: string }[];
  series_id?: string | null;
  episode?: number | null;
};

export type Campaign = { name: string; count: number };

export type TikTokCreatorInfo = {
  creator_username: string;
  privacy_level_options: string[];
  comment_disabled: boolean;
  duet_disabled: boolean;
  stitch_disabled: boolean;
  max_video_post_duration_sec: number;
};

export type Playlist = { id: string; title: string };

// ---------------------------------------------------------------------------------------------------------
// Templates, assets, analytics
// ---------------------------------------------------------------------------------------------------------

export type Template = { id: string; kind: 'text' | 'hashtags'; name: string; body: string; updated_at: string };

export type AssetKind = 'audio' | 'image' | 'video' | 'font' | 'other';
export type AssetFolder = { id: string; parent_id: string | null; name: string; asset_count: number };
export type Asset = {
  id: string;
  folder_id: string | null;
  name: string;
  kind: AssetKind;
  content_type: string;
  size: number;
  duration_ms: number | null;
  width: number | null;
  height: number | null;
  tags: string[];
  license_note: string;
  uploaded_by: UserRef;
  created_at: string;
  used_in: { id: string; title: string }[];
};
export type AssetUsage = { bytes: number; quota_bytes: number | null };

export type Metrics = {
  views: number;
  likes: number;
  comments: number;
  shares: number;
  saves: number | null;
  reach: number | null;
  watch_time_minutes: number | null;
  avg_view_duration_s: number | null;
};

export type AnalyticsOverview = {
  totals: Metrics;
  previous_totals: Metrics;
  by_platform: {
    platform: Platform;
    views: number;
    likes: number;
    comments: number;
    shares: number;
    followers: number | null;
    follower_delta: number | null;
  }[];
  daily: { date: string; youtube: number; tiktok: number; instagram: number }[];
  top_posts: { post_id: string; title: string; platforms: Platform[]; views: number; avg_view_duration_s: number | null }[];
  last_sync_at: string | null;
};

export type PostAnalytics = {
  targets: { target_id: string; channel: ChannelRef; latest: Metrics | null; series: ({ at: string } & Metrics)[] }[];
};

export type YouTubeAnalytics = {
  retention: { ratio: number; watch_ratio: number }[];
  traffic_sources: { source: string; views: number }[];
};

// ---------------------------------------------------------------------------------------------------------
// Transport
// ---------------------------------------------------------------------------------------------------------

/** Every failed Hub or local call surfaces as a HubError with a German, user-presentable message. */
export class HubError extends Error {
  readonly status: number;
  readonly code: string;
  /** Technical detail from local commands (tooltips, logs); never the main text. */
  readonly detail?: string;
  constructor(status: number, code: string, message: string, detail?: string) {
    super(message);
    this.name = 'HubError';
    this.status = status;
    this.code = code;
    this.detail = detail;
  }
}

type RawError = { code?: string; message?: string; status?: number; detail?: string };

export function toHubError(err: unknown): HubError {
  if (err instanceof HubError) return err;
  if (err && typeof err === 'object' && 'message' in err) {
    const raw = err as RawError;
    return new HubError(raw.status ?? 0, raw.code ?? 'internal', raw.message ?? 'Unbekannter Fehler.', raw.detail);
  }
  return new HubError(0, 'internal', typeof err === 'string' ? err : 'Unbekannter Fehler.');
}

let unauthenticatedHandler: (() => void) | null = null;

/** The app registers a handler that returns to the login screen when the Hub rejects the token. */
export function onUnauthenticated(handler: (() => void) | null) {
  unauthenticatedHandler = handler;
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (err) {
    const error = toHubError(err);
    if (error.status === 401 && command !== 'login') unauthenticatedHandler?.();
    throw error;
  }
}

type ApiResponse = { status: number; body: unknown };

function unwrap<T>(res: ApiResponse): T {
  if (res.status >= 200 && res.status < 300) return res.body as T;
  const error = (res.body as { error?: { code?: string; message?: string } } | null)?.error;
  const err = new HubError(res.status, error?.code ?? 'http', error?.message ?? `Der Hub hat mit Status ${res.status} geantwortet.`);
  if (res.status === 401) unauthenticatedHandler?.();
  throw err;
}

type Method = 'GET' | 'POST' | 'PATCH' | 'PUT' | 'DELETE';

export async function request<T>(method: Method, path: string, body?: unknown): Promise<T> {
  const res = await call<ApiResponse>('api', { method, path, body: body ?? null });
  return unwrap<T>(res);
}

/** Builds `path?key=value…`, skipping empty values; arrays become repeated keys. */
export function withQuery(path: string, query: Record<string, string | number | null | undefined | (string | number)[]>): string {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value === null || value === undefined || value === '') continue;
    if (Array.isArray(value)) value.forEach((v) => params.append(key, String(v)));
    else params.append(key, String(value));
  }
  const qs = params.toString();
  return qs ? `${path}?${qs}` : path;
}

// ---------------------------------------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------------------------------------

export type SessionInfo = { hub_url: string; me: Me };

export const session = {
  probe: (hubUrl: string) => call<{ hub_url: string; ok: boolean; status: number }>('hub_probe', { hubUrl }),
  login: (hubUrl: string, email: string, password: string, remember: boolean) =>
    call<Me>('login', { hubUrl, email, password, remember }),
  logout: () => call<void>('logout'),
  current: () => call<SessionInfo | null>('session'),
};

// ---------------------------------------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------------------------------------

export type UploadKind = 'media' | 'asset';

export const files = {
  /** Raw bytes of a Hub resource, e.g. `/api/media/:id/content`. */
  bytes: async (path: string) => call<ArrayBuffer>('api_bytes', { path }),
  upload: async <T>(uploadId: string, kind: UploadKind, filePath: string, query: Record<string, string>) =>
    unwrap<T>(await call<ApiResponse>('upload', { uploadId, kind, filePath, query })),
  cancelUpload: (uploadId: string) => call<void>('cancel_upload', { uploadId }),
  saveDownload: (path: string, targetFile: string) => call<number>('save_download', { path, targetFile }),
  cacheMedia: (path: string, cacheKey: string) => call<string>('cache_media', { path, cacheKey }),
  /**
   * Lets the webview read a local file. `trusted` only for files the user picked on this computer; paths from a
   * project of the Hub or an agent pass `restricted` and must lie in an allowed media folder or the cache.
   */
  registerLocal: (path: string, trust: 'trusted' | 'restricted') => call<void>('register_local_file', { path, trust }),
  size: (path: string) => call<number>('file_size', { path }),
};

// ---------------------------------------------------------------------------------------------------------
// Endpoints
// ---------------------------------------------------------------------------------------------------------

export type PostQuery = { status?: PostStatus; campaign?: string; from?: string; to?: string; q?: string };

export const hub = {
  me: () => request<Me>('GET', '/api/me'),

  channels: () => request<Channel[]>('GET', '/api/channels'),
  tiktokCreatorInfo: (channelId: string) => request<TikTokCreatorInfo>('GET', `/api/channels/${channelId}/tiktok/creator-info`),
  youtubePlaylists: (channelId: string) => request<Playlist[]>('GET', `/api/channels/${channelId}/youtube/playlists`),

  mediaContentPath: (mediaId: string) => `/api/media/${mediaId}/content`,

  posts: (query: PostQuery = {}) => request<Post[]>('GET', withQuery('/api/posts', query)),
  campaigns: () => request<Campaign[]>('GET', '/api/posts/campaigns'),
  post: (id: string) => request<Post>('GET', `/api/posts/${id}`),
  createPost: (input: PostInput) => request<Post>('POST', '/api/posts', input),
  updatePost: (id: string, input: Partial<PostInput>) => request<Post>('PATCH', `/api/posts/${id}`, input),
  deletePost: (id: string) => request<null>('DELETE', `/api/posts/${id}`),
  submitPost: (id: string) => request<Post>('POST', `/api/posts/${id}/submit`),
  approvePost: (id: string) => request<Post>('POST', `/api/posts/${id}/approve`),
  rejectPost: (id: string, reason?: string) => request<Post>('POST', `/api/posts/${id}/reject`, reason ? { reason } : {}),
  schedulePost: (id: string, scheduledAt: string | null) => request<Post>('POST', `/api/posts/${id}/schedule`, { scheduled_at: scheduledAt }),
  unschedulePost: (id: string) => request<Post>('POST', `/api/posts/${id}/unschedule`),
  setVisibility: (postId: string, targetId: string, privacy: YouTubePrivacy) =>
    request<Target>('POST', `/api/posts/${postId}/targets/${targetId}/visibility`, { privacy }),
  retryTarget: (postId: string, targetId: string) => request<Target>('POST', `/api/posts/${postId}/targets/${targetId}/retry`),

  templates: () => request<Template[]>('GET', '/api/templates'),
  createTemplate: (input: { kind: Template['kind']; name: string; body: string }) => request<Template>('POST', '/api/templates', input),
  updateTemplate: (id: string, input: { name?: string; body?: string }) => request<Template>('PATCH', `/api/templates/${id}`, input),
  deleteTemplate: (id: string) => request<null>('DELETE', `/api/templates/${id}`),

  assetFolders: () => request<AssetFolder[]>('GET', '/api/assets/folders'),
  createAssetFolder: (name: string, parentId: string | null) =>
    request<AssetFolder>('POST', '/api/assets/folders', { name, parent_id: parentId }),
  updateAssetFolder: (id: string, input: { name?: string; parent_id?: string | null }) =>
    request<AssetFolder>('PATCH', `/api/assets/folders/${id}`, input),
  deleteAssetFolder: (id: string) => request<null>('DELETE', `/api/assets/folders/${id}`),
  assets: (query: { folder_id?: string; kind?: AssetKind; q?: string }) => request<Asset[]>('GET', withQuery('/api/assets', query)),
  assetUsage: () => request<AssetUsage>('GET', '/api/assets/usage'),
  updateAsset: (id: string, input: { name?: string; folder_id?: string | null; tags?: string[]; license_note?: string }) =>
    request<Asset>('PATCH', `/api/assets/${id}`, input),
  deleteAsset: (id: string) => request<null>('DELETE', `/api/assets/${id}`),
  assetContentPath: (id: string) => `/api/assets/${id}/content`,

  analyticsOverview: (query: { from: string; to: string; channel_id?: string[] }) =>
    request<AnalyticsOverview>('GET', withQuery('/api/analytics/overview', query)),
  postAnalytics: (id: string) => request<PostAnalytics>('GET', `/api/analytics/posts/${id}`),
  postYouTubeAnalytics: (id: string) => request<YouTubeAnalytics>('GET', `/api/analytics/posts/${id}/youtube`),
  /** CSV export; `channelIds` limits it to those channels (like the overview filter). */
  analyticsExportPath: (from: string, to: string, channelIds?: string[]) => withQuery('/api/analytics/export', { from, to, channel_id: channelIds }),
};

export function errorMessage(err: unknown): string {
  if (err instanceof HubError) return err.message;
  if (err instanceof Error) return err.message;
  return 'Unbekannter Fehler.';
}
