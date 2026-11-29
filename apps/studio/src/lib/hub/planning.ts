/**
 * Hub client for planning and review (docs/api.md, H2): timecode comments, series, calendar occasions and
 * holidays, best posting times. Kept apart from lib/hub.ts so parallel work there stays easy to merge.
 */
import { request, withQuery, type ChannelRef, type PostStatus, type UserRef } from '../hub';

// ---------------------------------------------------------------------------------------------------------
// Review comments (pinned to a video position)
// ---------------------------------------------------------------------------------------------------------

export type ReviewComment = {
  id: string;
  post_id: string;
  parent_id: string | null;
  author: UserRef | null;
  body: string;
  /** 0 … 86 400 000; null = about the whole post. */
  timecode_ms: number | null;
  resolved: boolean;
  resolved_at: string | null;
  resolved_by: UserRef | null;
  created_at: string;
  edited_at: string | null;
  replies?: ReviewComment[];
};

export const REVIEW_COMMENT_MAX = 5000;

// ---------------------------------------------------------------------------------------------------------
// Series
// ---------------------------------------------------------------------------------------------------------

export type Cadence =
  | { kind: 'weekly'; weekdays: number[]; time: string; every_weeks?: number; start?: string }
  | { kind: 'interval'; every_days: number; start: string; time: string };

export type Series = {
  id: string;
  name: string;
  description: string;
  channels: ChannelRef[];
  cadence: Cadence;
  template_id: string | null;
  checklist: { label: string }[];
  color: string | null;
  active: boolean;
  post_count: number;
  created_at: string;
  updated_at: string;
};

export type SeriesInput = {
  name: string;
  description?: string;
  channel_ids?: string[];
  cadence: Cadence;
  template_id?: string | null;
  checklist?: string[];
  color?: string | null;
  active?: boolean;
};

export type SlotPost = { id: string; title: string; status: PostStatus; episode: number | null; at: string | null };
export type SlotStatus = 'filled' | 'missing' | 'open';
export type Slot = { at: string; date: string; status: SlotStatus; post: SlotPost | null };
export type SeriesSlots = { series_id: string; from: string; to: string; slots: Slot[]; unassigned: SlotPost[] };

// ---------------------------------------------------------------------------------------------------------
// Calendar
// ---------------------------------------------------------------------------------------------------------

export type CalendarEventKind = 'holiday' | 'event' | 'campaign' | 'reminder';

export type CalendarEvent = {
  id: string;
  title: string;
  description: string;
  kind: CalendarEventKind;
  starts_on: string;
  ends_on: string | null;
  channel: ChannelRef | null;
  series_id: string | null;
  reminder_days_before: number | null;
  created_by: UserRef | null;
  created_at: string;
  updated_at: string;
};

export type CalendarEventInput = {
  title: string;
  description?: string;
  kind?: CalendarEventKind;
  starts_on: string;
  ends_on?: string | null;
  channel_id?: string | null;
  series_id?: string | null;
  reminder_days_before?: number | null;
};

export type Holiday = { date: string; name: string; nationwide: boolean; states: string[]; note: string | null };
export type CalendarRange = { from: string; to: string; events: CalendarEvent[]; holidays: Holiday[] };

// ---------------------------------------------------------------------------------------------------------
// Best posting times
// ---------------------------------------------------------------------------------------------------------

export type Confidence = 'low' | 'medium' | 'high';
export type TimeSource = 'own_data' | 'mixed' | 'defaults';
export type Recommendation = { weekday: number; hour: number; score: number; confidence: Confidence; posts: number; source: 'own_data' | 'default' };
export type BestTimes = {
  channel: ChannelRef;
  source: TimeSource;
  note: string;
  sample_size: number;
  published: number;
  buckets: { weekday: number; hour: number; posts: number; score: number; confidence: Confidence }[];
  recommendations: Recommendation[];
};
export type NextBestTime = { at: string; local: string; weekday: number; hour: number; score: number; confidence: Confidence; source: TimeSource; note: string };

// ---------------------------------------------------------------------------------------------------------
// Endpoints
// ---------------------------------------------------------------------------------------------------------

export const planning = {
  comments: (postId: string) => request<ReviewComment[]>('GET', `/api/posts/${postId}/comments`),
  addComment: (postId: string, input: { body: string; timecode_ms?: number | null; parent_id?: string | null }) =>
    request<ReviewComment>('POST', `/api/posts/${postId}/comments`, input),
  editComment: (postId: string, id: string, input: { body?: string; timecode_ms?: number | null }) =>
    request<ReviewComment>('PATCH', `/api/posts/${postId}/comments/${id}`, input),
  deleteComment: (postId: string, id: string) => request<null>('DELETE', `/api/posts/${postId}/comments/${id}`),
  resolveComment: (postId: string, id: string, resolved: boolean) =>
    request<ReviewComment>('POST', `/api/posts/${postId}/comments/${id}/resolve`, { resolved }),

  series: (active?: boolean) => request<Series[]>('GET', withQuery('/api/series', { active: active === undefined ? undefined : String(active) })),
  createSeries: (input: SeriesInput) => request<Series>('POST', '/api/series', input),
  updateSeries: (id: string, input: Partial<SeriesInput>) => request<Series>('PATCH', `/api/series/${id}`, input),
  deleteSeries: (id: string) => request<null>('DELETE', `/api/series/${id}`),
  seriesSlots: (id: string, from: string, to: string) => request<SeriesSlots>('GET', withQuery(`/api/series/${id}/slots`, { from, to })),

  calendar: (query: { from: string; to: string; holidays?: boolean; channel_id?: string }) =>
    request<CalendarRange>(
      'GET',
      withQuery('/api/calendar', { from: query.from, to: query.to, holidays: query.holidays === false ? 'false' : undefined, channel_id: query.channel_id }),
    ),
  createEvent: (input: CalendarEventInput) => request<CalendarEvent>('POST', '/api/calendar/events', input),
  updateEvent: (id: string, input: Partial<CalendarEventInput>) => request<CalendarEvent>('PATCH', `/api/calendar/events/${id}`, input),
  deleteEvent: (id: string) => request<null>('DELETE', `/api/calendar/events/${id}`),

  bestTimes: (channelId: string) => request<BestTimes>('GET', `/api/insights/best-times/${channelId}`),
  nextBestTime: (channelId: string, after?: string, minGapHours?: number) =>
    request<NextBestTime>('GET', withQuery(`/api/insights/best-times/${channelId}/next`, { after, min_gap_hours: minGapHours })),
};

export const planningKeys = {
  comments: (postId: string) => ['review-comments', postId] as const,
  series: ['series'] as const,
  seriesSlots: (id: string, from: string, to: string) => ['series', id, 'slots', from, to] as const,
  calendar: (params: object) => ['calendar-events', params] as const,
  allCalendar: ['calendar-events'] as const,
  bestTimes: (channelId: string) => ['best-times', channelId] as const,
  nextBestTime: (channelId: string, after: string) => ['best-times', channelId, 'next', after] as const,
};

// ---------------------------------------------------------------------------------------------------------
// Labels
// ---------------------------------------------------------------------------------------------------------

export const WEEKDAY_SHORT = ['Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa', 'So'];
export const WEEKDAY_LONG = ['Montag', 'Dienstag', 'Mittwoch', 'Donnerstag', 'Freitag', 'Samstag', 'Sonntag'];

export const CONFIDENCE_LABEL: Record<Confidence, string> = { high: 'sicher', medium: 'mittel', low: 'unsicher' };

export const EVENT_KIND_LABEL: Record<CalendarEventKind, string> = {
  event: 'Ereignis',
  campaign: 'Kampagne',
  reminder: 'Erinnerung',
  holiday: 'Feiertag',
};

/** "Di, Do · 18:00", "alle 2 Wochen Mo · 09:00", "alle 3 Tage · 12:00". */
export function cadenceLabel(c: Cadence): string {
  if (c.kind === 'interval') return `${c.every_days === 1 ? 'täglich' : `alle ${c.every_days} Tage`} · ${c.time}`;
  const days = [...c.weekdays].sort().map((d) => WEEKDAY_SHORT[d - 1]).join(', ');
  const every = c.every_weeks && c.every_weeks > 1 ? `alle ${c.every_weeks} Wochen ` : '';
  return `${every}${days || '–'} · ${c.time}`;
}
