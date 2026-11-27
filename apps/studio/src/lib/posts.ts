import type { Platform, Post, Target } from './hub';

/** Effective publish time of a target: its own override, else the post's time. */
export function targetTime(post: Post, target: Target): string | null {
  return target.scheduled_at ?? post.scheduled_at;
}

/** When a post appears on the timeline: schedule, earliest per-channel time, or first publication. */
export function effectiveTime(post: Post): string | null {
  if (post.scheduled_at) return post.scheduled_at;
  const times = post.targets.map((t) => t.scheduled_at ?? t.published_at).filter((t): t is string => !!t);
  if (times.length === 0) return null;
  return times.reduce((a, b) => (new Date(a) < new Date(b) ? a : b));
}

export function postPlatforms(post: Post): Platform[] {
  const set = new Set(post.targets.map((t) => t.channel.platform));
  return (['youtube', 'tiktok', 'instagram'] as Platform[]).filter((p) => set.has(p));
}

export const isFailed = (post: Post) => post.status === 'failed' || post.status === 'partially_failed';
export const isLocked = (post: Post) => post.status === 'scheduled' || post.status === 'publishing' || post.status === 'published' || isFailed(post);
export const isEditableStatus = (post: Post) => post.status === 'draft' || post.status === 'in_review' || post.status === 'approved';
export const isActive = (post: Post) =>
  post.status === 'publishing' || post.targets.some((t) => t.status === 'uploading' || t.status === 'processing');
