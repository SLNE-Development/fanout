import { formatAbsolute, formatRelative } from '@fanout/ui/format';
import { CalendarClock, MessageSquare } from 'lucide-react';
import type { Post } from '../api';
import { postTime } from '../lib';
import { Link } from '../router';
import { ChannelList, PostThumb, StatusBadge } from './common';

/** One post in a list: preview, title, channels, planned time. Tapping opens the detail screen. */
export function PostCard({ post, showStatus = false }: { post: Post; showStatus?: boolean }) {
  const when = postTime(post);
  const open = post.open_comment_count ?? 0;
  return (
    <Link
      to={`/post/${post.id}`}
      className="flex gap-3 rounded-lg border border-line bg-surface p-2.5 active:bg-surface-raised"
    >
      <PostThumb post={post} className="h-24 w-[4.5rem]" />
      <div className="flex min-w-0 flex-1 flex-col gap-1 py-0.5">
        <div className="flex items-start gap-2">
          <p className="line-clamp-2 min-w-0 flex-1 font-semibold">{post.title || 'Ohne Titel'}</p>
          {showStatus && <StatusBadge status={post.status} className="mt-0.5" />}
        </div>
        <ChannelList channels={post.targets.map((t) => t.channel)} />
        <div className="mt-auto flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-muted">
          <span className="inline-flex items-center gap-1" title={when ? formatAbsolute(when) : undefined}>
            <CalendarClock aria-hidden="true" className="size-3.5" />
            {when ? formatRelative(when) : 'Kein Termin'}
          </span>
          {open > 0 && (
            <span className="inline-flex items-center gap-1 text-warning">
              <MessageSquare aria-hidden="true" className="size-3.5" />
              {open} offen
            </span>
          )}
          <span className="truncate">von {post.created_by.name}</span>
        </div>
      </div>
    </Link>
  );
}
