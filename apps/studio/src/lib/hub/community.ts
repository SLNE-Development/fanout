/**
 * Hub client for platform and community features (docs/api.md, H3): manual tasks (YouTube community posts),
 * the comment inbox, trend radar, ideas, and the compare / drop-off analytics.
 */
import { request, withQuery, type ChannelRef, type Media, type TargetStatus, type UserRef } from '../hub';

// ---------------------------------------------------------------------------------------------------------
// Manual tasks
// ---------------------------------------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------------------------------------
// Comment inbox (comments from the platforms)
// ---------------------------------------------------------------------------------------------------------

export type Sentiment = 'positive' | 'neutral' | 'negative' | 'question';

export type InboxComment = {
  id: string;
  channel: ChannelRef;
  remote_id: string;
  remote_media_id: string;
  post_id: string | null;
  target_id: string | null;
  post_title: string | null;
  author_name: string;
  text: string;
  like_count: number;
  reply_count: number;
  published_at: string;
  answered: boolean;
  hidden: boolean;
  done_at: string | null;
  sentiment: Sentiment | null;
  url: string | null;
};

export type InboxQuery = {
  status?: 'open' | 'done' | 'all';
  unanswered?: boolean;
  channel_id?: string;
  post_id?: string;
  sentiment?: Sentiment | 'none';
  q?: string;
  before?: string;
  limit?: number;
};

export const INBOX_REPLY_MAX = 2200;

// ---------------------------------------------------------------------------------------------------------
// Trends and ideas
// ---------------------------------------------------------------------------------------------------------

export type Watchlist = {
  id: string;
  name: string;
  keywords: string[];
  region_code: string;
  category_id: string | null;
  created_at: string;
  last_search_at: string | null;
};
export type WatchlistInput = { name: string; keywords?: string[]; region_code?: string; category_id?: string | null };

export type TrendScope = {
  scope: string;
  kind: 'chart' | 'search';
  region: string | null;
  category_id: string | null;
  watchlist_id: string | null;
  keyword: string | null;
  last_run_at: string;
};
export type RisingTerm = { term: string; scope: string; videos: number; velocity: number; previous_velocity: number | null; growth: number | null; is_new: boolean };
export type TrendVideo = {
  scope: string;
  video_id: string;
  title: string;
  channel_title: string;
  tags: string[];
  views: number;
  published_at: string | null;
  rank: number;
  views_per_hour: number;
  url: string;
};
export type OwnHashtag = { tag: string; posts: number; views_last_7d: number; views_previous_7d: number; growth: number | null };
export type Trends = { scopes: TrendScope[]; rising: RisingTerm[]; top_videos: TrendVideo[]; own_hashtags: OwnHashtag[] };

export type Idea = { id: string; title: string; note: string; source_link: string | null; created_by: UserRef | null; created_at: string; updated_at: string };
export type IdeaInput = { title: string; note?: string; source_link?: string | null };

// ---------------------------------------------------------------------------------------------------------
// Analytics: compare and retention
// ---------------------------------------------------------------------------------------------------------

export type CompareRow = {
  target_id: string;
  channel: ChannelRef;
  status: TargetStatus;
  published_at: string | null;
  remote_url: string | null;
  snapshot_at: string | null;
  views: number | null;
  views_24h: number | null;
  likes: number | null;
  comments: number | null;
  shares: number | null;
  saves: number | null;
  reach: number | null;
  watch_time_minutes: number | null;
  avg_view_duration_s: number | null;
  avg_view_ratio: number | null;
  engagement: number | null;
  engagement_rate: number | null;
  follower_gain: number | null;
};

export type Retention = {
  target_id: string;
  video_id: string;
  duration_ms: number | null;
  points: { ratio: number; at_ms: number | null; audience_watch_ratio: number; relative_retention: number | null }[];
  biggest_drop_at: number | null;
};

// ---------------------------------------------------------------------------------------------------------
// Endpoints
// ---------------------------------------------------------------------------------------------------------

export const community = {
  manualTasks: (status: 'open' | 'done' | 'dismissed' | 'all' = 'open') => request<ManualTask[]>('GET', withQuery('/api/manual-tasks', { status })),
  completeTask: (id: string, remoteUrl?: string) => request<ManualTask>('POST', `/api/manual-tasks/${id}/done`, remoteUrl ? { remote_url: remoteUrl } : {}),
  dismissTask: (id: string) => request<ManualTask>('POST', `/api/manual-tasks/${id}/dismiss`),

  inbox: (query: InboxQuery) =>
    request<InboxComment[]>('GET', withQuery('/api/comments', { ...query, unanswered: query.unanswered ? 'true' : undefined })),
  reply: (id: string, text: string) => request<InboxComment>('POST', `/api/comments/${id}/reply`, { text }),
  hide: (id: string, hidden: boolean) => request<InboxComment>('POST', `/api/comments/${id}/hide`, { hidden }),
  remove: (id: string) => request<null>('DELETE', `/api/comments/${id}`),
  markDone: (id: string, done: boolean) => request<InboxComment>('POST', `/api/comments/${id}/done`, { done }),
  setSentiments: (labels: { id: string; sentiment: Sentiment | null }[]) => request<{ updated: number }>('POST', '/api/comments/sentiment', { labels }),
  syncInbox: (channelId?: string) => request<null>('POST', '/api/comments/sync', channelId ? { channel_id: channelId } : {}),

  trends: (query: { scope?: string; watchlist_id?: string } = {}) => request<Trends>('GET', withQuery('/api/trends', query)),
  syncTrends: () => request<null>('POST', '/api/trends/sync'),
  watchlists: () => request<Watchlist[]>('GET', '/api/trends/watchlists'),
  createWatchlist: (input: WatchlistInput) => request<Watchlist>('POST', '/api/trends/watchlists', input),
  updateWatchlist: (id: string, input: Partial<WatchlistInput>) => request<Watchlist>('PATCH', `/api/trends/watchlists/${id}`, input),
  deleteWatchlist: (id: string) => request<null>('DELETE', `/api/trends/watchlists/${id}`),

  ideas: (q?: string) => request<Idea[]>('GET', withQuery('/api/ideas', { q })),
  createIdea: (input: IdeaInput) => request<Idea>('POST', '/api/ideas', input),
  updateIdea: (id: string, input: Partial<IdeaInput>) => request<Idea>('PATCH', `/api/ideas/${id}`, input),
  deleteIdea: (id: string) => request<null>('DELETE', `/api/ideas/${id}`),

  compare: (postId: string) => request<CompareRow[]>('GET', `/api/analytics/posts/${postId}/compare`),
  retention: (targetId: string) => request<Retention>('GET', `/api/analytics/targets/${targetId}/retention`),
};

export const communityKeys = {
  manualTasks: (status: string) => ['manual-tasks', status] as const,
  allManualTasks: ['manual-tasks'] as const,
  inbox: (query: object) => ['inbox', query] as const,
  allInbox: ['inbox'] as const,
  trends: (query: object) => ['trends', query] as const,
  allTrends: ['trends'] as const,
  watchlists: ['watchlists'] as const,
  ideas: (q: string) => ['ideas', q] as const,
  allIdeas: ['ideas'] as const,
  compare: (postId: string) => ['analytics-compare', postId] as const,
  retention: (targetId: string) => ['analytics-retention', targetId] as const,
};

export const SENTIMENT_LABEL: Record<Sentiment, string> = {
  positive: 'Positiv',
  neutral: 'Neutral',
  negative: 'Negativ',
  question: 'Frage',
};
