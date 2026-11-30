/**
 * Typed client for the parts of the Fanout Hub API the mobile app uses (see docs/api.md). Like the admin UI it is
 * served by the Hub itself and authenticates with the `fanout_session` cookie (`credentials: 'same-origin'`).
 */

export type Platform = 'youtube' | 'tiktok' | 'instagram';
export type UserRef = { id: string; name: string; email: string };
export type ChannelRef = { id: string; platform: Platform; display_name: string };

export type Me = {
  id: string;
  email: string;
  name: string;
  permissions: string[];
  channel_permissions: Record<string, string[]>;
  is_admin: boolean;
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

export type PostStatus = 'draft' | 'in_review' | 'approved' | 'scheduled' | 'publishing' | 'published' | 'partially_failed' | 'failed';
export type TargetStatus = 'pending' | 'scheduled' | 'uploading' | 'processing' | 'manual' | 'published' | 'failed';

/** Platform options; only the fields the app shows are typed. */
export type TargetOptions = {
  title?: string;
  description?: string;
  tags?: string[];
  privacy?: string;
  privacy_level?: string;
  media_type?: string;
  poll_options?: string[];
  first_comment?: string | null;
  [key: string]: unknown;
};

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
  /** Result of the automatic first comment; null when none was asked for. */
  first_comment?: { status: 'pending' | 'done' | 'failed'; comment_id?: string; error?: string; at?: string } | null;
};

export type Cover = { kind: 'frame'; time_ms: number } | { kind: 'image'; media_id: string } | null;

export type Post = {
  id: string;
  title: string;
  description: string;
  campaign: string | null;
  status: PostStatus;
  /** video: one video; gallery: images/videos in `media_items`; youtube_community: text + images or a poll. */
  kind?: 'video' | 'gallery' | 'youtube_community';
  media: Media | null;
  media_items?: (Media & { alt_text: string })[];
  cover: Cover;
  scheduled_at: string | null;
  created_by: UserRef;
  approved_by: UserRef | null;
  created_at: string;
  updated_at: string;
  targets: Target[];
  comment_count?: number;
  open_comment_count?: number;
};

export type Comment = {
  id: string;
  post_id: string;
  parent_id: string | null;
  author: UserRef | null;
  body: string;
  timecode_ms: number | null;
  resolved: boolean;
  resolved_at: string | null;
  resolved_by: UserRef | null;
  created_at: string;
  edited_at: string | null;
  replies?: Comment[];
};

export type ProposalStatus = 'pending' | 'approved' | 'rejected' | 'expired' | 'failed';

export type Proposal = {
  id: string;
  command: string;
  input: Record<string, unknown>;
  summary: string;
  reason: string | null;
  requested_by: string;
  requested_by_name: string | null;
  token_id: string | null;
  status: ProposalStatus;
  decided_by: string | null;
  decided_by_name: string | null;
  decided_at: string | null;
  decision_note: string | null;
  result: unknown;
  error: string | null;
  created_at: string;
  expires_at: string;
};

export type CalendarEvent = {
  id: string;
  title: string;
  description: string;
  kind: 'holiday' | 'event' | 'campaign' | 'reminder';
  starts_on: string;
  ends_on: string | null;
  channel: ChannelRef | null;
  series_id: string | null;
};

export type Holiday = { date: string; name: string; nationwide: boolean; states: string[]; note: string | null };

export type Calendar = { from: string; to: string; events: CalendarEvent[]; holidays: Holiday[] };

/** A YouTube community post that is due and has to be posted by hand (no public API for it). */
export type ManualTask = {
  id: string;
  kind: 'youtube_community';
  post_id: string;
  target_id: string;
  channel: ChannelRef;
  title: string;
  payload: { post_title: string; text: string; image_media_ids: string[]; poll_options: string[] };
  images: Media[];
  deep_link: string;
  status: 'open' | 'done' | 'dismissed';
  due_at: string;
  created_at: string;
  done_at: string | null;
};

/** Only the fields the week view needs. */
export type Series = { id: string; name: string; color: string | null; active: boolean; channels: ChannelRef[] };
export type SlotPost = { id: string; title: string; status: PostStatus; episode: number | null; at: string | null };
export type Slot = { at: string; date: string; status: 'filled' | 'missing' | 'open'; post: SlotPost | null };
export type SeriesSlots = { series_id: string; from: string; to: string; slots: Slot[]; unassigned: SlotPost[] };

// ---------------------------------------------------------------------------------------------------------------
// Transport

/** A non-2xx response. `message` is German and safe to show. */
export class ApiError extends Error {
  readonly status: number;
  readonly code: string;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
  }
}

let unauthorizedHandler: (() => void) | null = null;

/** Registers what happens when any request (except the login itself) comes back with 401. */
export function onUnauthorized(handler: () => void): void {
  unauthorizedHandler = handler;
}

type Query = Record<string, string | number | boolean | undefined | null>;
type RequestOptions = { method?: string; body?: unknown; query?: Query; skipAuthRedirect?: boolean };

async function request<T>(path: string, { method = 'GET', body, query, skipAuthRedirect = false }: RequestOptions = {}): Promise<T> {
  let url = path;
  if (query) {
    const params = new URLSearchParams();
    for (const [key, value] of Object.entries(query)) {
      if (value !== undefined && value !== null && value !== '') params.set(key, String(value));
    }
    const qs = params.toString();
    if (qs) url += `?${qs}`;
  }

  let response: Response;
  try {
    response = await fetch(url, {
      method,
      credentials: 'same-origin',
      cache: 'no-store',
      headers: { Accept: 'application/json', ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}) },
      body: body !== undefined ? JSON.stringify(body) : undefined,
    });
  } catch {
    throw new ApiError(0, 'network', 'Keine Verbindung zum Hub. Bitte Netz prüfen.');
  }

  if (response.status === 401 && !skipAuthRedirect) unauthorizedHandler?.();

  if (!response.ok) {
    let code = 'internal';
    let message = `Unerwarteter Fehler (${response.status}).`;
    try {
      const data = (await response.json()) as { error?: { code?: string; message?: string } };
      if (data.error?.code) code = data.error.code;
      if (data.error?.message) message = data.error.message;
    } catch {
      // body was not JSON – keep the generic message
    }
    throw new ApiError(response.status, code, message);
  }

  if (response.status === 204) return undefined as T;
  const text = await response.text();
  return (text ? JSON.parse(text) : undefined) as T;
}

const enc = encodeURIComponent;

/** URL a `<video>`/`<img>` element can load a post media file from (cookie auth, range requests). */
export function mediaStreamUrl(mediaId: string): string {
  return `/api/media/${enc(mediaId)}/stream`;
}

export const api = {
  login: (email: string, password: string) =>
    request<{ token: string; user: Me }>('/api/auth/login', { method: 'POST', body: { email, password }, skipAuthRedirect: true }),
  logout: () => request<void>('/api/auth/logout', { method: 'POST', skipAuthRedirect: true }),
  me: () => request<Me>('/api/me'),

  channels: () => request<(ChannelRef & { status: string })[]>('/api/channels'),

  posts: (query: { status?: PostStatus; from?: string; to?: string; q?: string } = {}) => request<Post[]>('/api/posts', { query }),
  post: (id: string) => request<Post>(`/api/posts/${enc(id)}`),
  approve: (id: string) => request<Post>(`/api/posts/${enc(id)}/approve`, { method: 'POST' }),
  reject: (id: string, reason: string) => request<Post>(`/api/posts/${enc(id)}/reject`, { method: 'POST', body: { reason: reason || undefined } }),

  comments: (postId: string) => request<Comment[]>(`/api/posts/${enc(postId)}/comments`),
  addComment: (postId: string, input: { body: string; timecode_ms?: number | null; parent_id?: string | null }) =>
    request<Comment>(`/api/posts/${enc(postId)}/comments`, { method: 'POST', body: input }),
  resolveComment: (postId: string, commentId: string, resolved: boolean) =>
    request<Comment>(`/api/posts/${enc(postId)}/comments/${enc(commentId)}/resolve`, { method: 'POST', body: { resolved } }),

  proposals: (status?: ProposalStatus) => request<Proposal[]>('/api/proposals', { query: { status } }),
  proposal: (id: string) => request<Proposal>(`/api/proposals/${enc(id)}`),
  approveProposal: (id: string, note: string) =>
    request<Proposal>(`/api/proposals/${enc(id)}/approve`, { method: 'POST', body: { note: note || undefined } }),
  rejectProposal: (id: string, note: string) =>
    request<Proposal>(`/api/proposals/${enc(id)}/reject`, { method: 'POST', body: { note: note || undefined } }),

  calendar: (from: string, to: string) => request<Calendar>('/api/calendar', { query: { from, to } }),
  series: () => request<Series[]>('/api/series', { query: { active: true } }),
  seriesSlots: (id: string, from: string, to: string) => request<SeriesSlots>(`/api/series/${enc(id)}/slots`, { query: { from, to } }),

  manualTasks: (status: 'open' | 'done' | 'dismissed' | 'all' = 'open') => request<ManualTask[]>('/api/manual-tasks', { query: { status } }),
  manualTaskDone: (id: string) => request<ManualTask>(`/api/manual-tasks/${enc(id)}/done`, { method: 'POST', body: {} }),
};

/** Query keys, kept in one place so mutations invalidate the right caches. */
export const keys = {
  me: ['me'] as const,
  channels: ['channels'] as const,
  posts: (filter: string) => ['posts', filter] as const,
  postsAll: ['posts'] as const,
  post: (id: string) => ['post', id] as const,
  comments: (postId: string) => ['comments', postId] as const,
  proposals: (status: string) => ['proposals', status] as const,
  proposalsAll: ['proposals'] as const,
  proposal: (id: string) => ['proposal', id] as const,
  calendar: (from: string) => ['calendar', from] as const,
  series: ['series'] as const,
  seriesSlots: (id: string, from: string) => ['series', id, 'slots', from] as const,
  manualTasks: ['manual-tasks'] as const,
};

/** Message for any thrown value. */
export function errorMessage(error: unknown): string {
  if (error instanceof ApiError) return error.message;
  if (error instanceof Error) return error.message;
  return 'Unbekannter Fehler.';
}
