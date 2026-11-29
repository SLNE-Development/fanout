import type { BadgeTone } from '@fanout/ui/components/badge';
import type { Post, PostStatus, Proposal, Target } from './api';

export const STATUS_LABEL: Record<PostStatus, string> = {
  draft: 'Entwurf',
  in_review: 'Zur Freigabe',
  approved: 'Freigegeben',
  scheduled: 'Geplant',
  publishing: 'Wird veröffentlicht',
  published: 'Veröffentlicht',
  partially_failed: 'Teilweise fehlgeschlagen',
  failed: 'Fehlgeschlagen',
};

export const STATUS_TONE: Record<PostStatus, BadgeTone> = {
  draft: 'muted',
  in_review: 'warning',
  approved: 'accent',
  scheduled: 'accent',
  publishing: 'accent',
  published: 'success',
  partially_failed: 'danger',
  failed: 'danger',
};

/** `75400` → `1:15`, `3723000` → `1:02:03`. */
export function formatTimecode(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const ss = String(s).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

/** When a target goes (or went) out: published time, its own schedule, else the post's. */
export function targetTime(post: Post, target: Target): string | null {
  return target.published_at ?? target.scheduled_at ?? post.scheduled_at;
}

/** The earliest planned or publish time of a post. */
export function postTime(post: Post): string | null {
  const times = post.targets.map((t) => targetTime(post, t)).filter((t): t is string => !!t);
  if (times.length === 0) return post.scheduled_at;
  return times.sort()[0] ?? null;
}

/** The post a proposal acts on, if it is a post command with an `id`. */
export function proposalPostId(proposal: Proposal): string | null {
  if (!proposal.command.startsWith('post.')) return null;
  const id = proposal.input.id;
  return typeof id === 'string' ? id : null;
}

/** German names of the commands agents typically propose. */
export const COMMAND_LABEL: Record<string, string> = {
  'post.approve': 'Freigeben',
  'post.schedule': 'Planen',
  'post.publish_now': 'Sofort veröffentlichen',
  'post.unschedule': 'Planung aufheben',
  'post.update': 'Ändern',
  'post.delete': 'Löschen',
  'asset.delete': 'Asset löschen',
  'template.delete': 'Vorlage löschen',
};

/** Local date `YYYY-MM-DD`. */
export function isoDate(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

/** Monday 00:00 (local) of the week containing `d`. */
export function startOfWeek(d: Date): Date {
  const out = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const day = (out.getDay() + 6) % 7; // Monday = 0
  out.setDate(out.getDate() - day);
  return out;
}

export function addDays(d: Date, days: number): Date {
  const out = new Date(d);
  out.setDate(out.getDate() + days);
  return out;
}

/** ISO week number. */
export function isoWeek(d: Date): number {
  const t = new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()));
  const day = t.getUTCDay() || 7;
  t.setUTCDate(t.getUTCDate() + 4 - day);
  const yearStart = new Date(Date.UTC(t.getUTCFullYear(), 0, 1));
  return Math.ceil(((t.getTime() - yearStart.getTime()) / 86_400_000 + 1) / 7);
}
