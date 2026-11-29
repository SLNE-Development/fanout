import { cn } from '@fanout/ui/cn';
import { Textarea } from '@fanout/ui/components/input';
import { EmptyState, ErrorState, InlineError, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { formatAbsolute, formatRelative } from '@fanout/ui/format';
import { useMutation, useQueryClient, type UseQueryResult } from '@tanstack/react-query';
import { Check, CornerDownRight, MessageSquare, RotateCcw, Send } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { api, type Comment, keys } from '../api';
import { formatTimecode } from '../lib';
import { TouchButton } from './common';

/** The comment a viewer is "at": the last one whose timecode has passed, while within a few seconds of it. */
export function activeCommentId(comments: Comment[], timeMs: number): string | null {
  let best: Comment | null = null;
  for (const c of comments) {
    if (c.timecode_ms === null || c.timecode_ms > timeMs + 250) continue;
    if (!best || (c.timecode_ms ?? 0) >= (best.timecode_ms ?? 0)) best = c;
  }
  if (!best || timeMs - (best.timecode_ms ?? 0) > 4000) return null;
  return best.id;
}

function useInvalidateComments(postId: string) {
  const queryClient = useQueryClient();
  return () => {
    void queryClient.invalidateQueries({ queryKey: keys.comments(postId) });
    // Counters on the post cards.
    void queryClient.invalidateQueries({ queryKey: keys.postsAll });
  };
}

function ReplyBox({ postId, parentId, onDone }: { postId: string; parentId: string; onDone: () => void }) {
  const [body, setBody] = useState('');
  const invalidate = useInvalidateComments(postId);
  const send = useMutation({
    mutationFn: () => api.addComment(postId, { body: body.trim(), parent_id: parentId }),
    onSuccess: () => {
      setBody('');
      invalidate();
      onDone();
    },
  });
  return (
    <form
      className="mt-2 flex flex-col gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        if (body.trim()) send.mutate();
      }}
    >
      <Textarea
        autoFocus
        value={body}
        onChange={(e) => setBody(e.target.value)}
        placeholder="Antwort schreiben…"
        maxLength={5000}
        className="min-h-20 scroll-mt-[62dvh] scroll-mb-40 rounded-md"
        aria-label="Antwort"
      />
      <InlineError error={send.error} />
      <div className="flex justify-end gap-2">
        <TouchButton variant="ghost" className="h-10" onClick={onDone}>
          Abbrechen
        </TouchButton>
        <TouchButton type="submit" variant="primary" className="h-10" disabled={!body.trim() || send.isPending}>
          {send.isPending ? <Spinner /> : <Send aria-hidden="true" />}
          Antworten
        </TouchButton>
      </div>
    </form>
  );
}

function CommentBody({ comment }: { comment: Comment }) {
  return (
    <>
      <div className="flex items-baseline gap-2 text-xs text-muted">
        <span className="font-semibold text-text">{comment.author?.name ?? 'Gelöschtes Konto'}</span>
        <span title={formatAbsolute(comment.created_at)}>{formatRelative(comment.created_at)}</span>
        {comment.edited_at && <span>(bearbeitet)</span>}
      </div>
      <p className="mt-0.5 text-[15px] break-words whitespace-pre-wrap">{comment.body}</p>
    </>
  );
}

function Thread({
  comment,
  postId,
  active,
  follow,
  canResolve,
  onSeek,
}: {
  comment: Comment;
  postId: string;
  active: boolean;
  /** Scroll into view when it becomes active (only while the video plays). */
  follow: boolean;
  canResolve: boolean;
  onSeek: (ms: number) => void;
}) {
  const [replying, setReplying] = useState(false);
  const ref = useRef<HTMLLIElement>(null);
  const invalidate = useInvalidateComments(postId);
  const toast = useToast();
  const resolve = useMutation({
    mutationFn: (resolved: boolean) => api.resolveComment(postId, comment.id, resolved),
    onSuccess: (_, resolved) => {
      invalidate();
      if (resolved) toast.success('Als erledigt markiert');
    },
    onError: (e) => toast.fail('Ändern fehlgeschlagen', e),
  });

  useEffect(() => {
    if (active && follow) ref.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }, [active, follow]);

  return (
    <li
      ref={ref}
      className={cn(
        'scroll-mt-[62dvh] scroll-mb-40 rounded-lg border bg-surface p-3 transition-colors',
        active ? 'border-primary bg-accent-soft' : 'border-line',
        comment.resolved && 'opacity-70',
      )}
    >
      <div className="flex gap-2.5">
        {comment.timecode_ms !== null ? (
          <button
            type="button"
            onClick={() => onSeek(comment.timecode_ms ?? 0)}
            className="h-8 shrink-0 cursor-pointer rounded-md border border-line bg-surface-raised px-2 font-mono text-sm font-semibold text-primary active:brightness-110"
            aria-label={`Zu ${formatTimecode(comment.timecode_ms)} springen`}
          >
            {formatTimecode(comment.timecode_ms)}
          </button>
        ) : (
          <span className="grid h-8 w-8 shrink-0 place-items-center text-muted" title="Ohne Zeitpunkt">
            <MessageSquare aria-hidden="true" className="size-4" />
          </span>
        )}
        <div
          className="min-w-0 flex-1"
          onClick={() => comment.timecode_ms !== null && onSeek(comment.timecode_ms)}
          role={comment.timecode_ms !== null ? 'presentation' : undefined}
        >
          <CommentBody comment={comment} />
          {comment.resolved && (
            <p className="mt-1 text-xs text-success">Erledigt{comment.resolved_by ? ` von ${comment.resolved_by.name}` : ''}</p>
          )}
        </div>
      </div>

      {(comment.replies?.length ?? 0) > 0 && (
        <ul className="mt-2 flex flex-col gap-2 border-l-2 border-line pl-3 ml-4">
          {comment.replies?.map((r) => (
            <li key={r.id}>
              <CommentBody comment={r} />
            </li>
          ))}
        </ul>
      )}

      {replying ? (
        <ReplyBox postId={postId} parentId={comment.id} onDone={() => setReplying(false)} />
      ) : (
        <div className="mt-2 flex justify-end gap-1">
          <TouchButton variant="ghost" className="h-9 px-3 text-sm text-muted" onClick={() => setReplying(true)}>
            <CornerDownRight aria-hidden="true" />
            Antworten
          </TouchButton>
          {canResolve && (
            <TouchButton
              variant="ghost"
              className={cn('h-9 px-3 text-sm', comment.resolved ? 'text-muted' : 'text-success')}
              disabled={resolve.isPending}
              onClick={() => resolve.mutate(!comment.resolved)}
            >
              {resolve.isPending ? <Spinner /> : comment.resolved ? <RotateCcw aria-hidden="true" /> : <Check aria-hidden="true" />}
              {comment.resolved ? 'Wieder öffnen' : 'Erledigt'}
            </TouchButton>
          )}
        </div>
      )}
    </li>
  );
}

/** Comment threads of a post, synced with the player: tap a timecode to jump there; the current one is highlighted. */
export function CommentList({
  postId,
  query,
  timeMs,
  playing,
  canResolve,
  onSeek,
  hasVideo = true,
}: {
  postId: string;
  query: UseQueryResult<Comment[]>;
  timeMs: number;
  playing: boolean;
  canResolve: boolean;
  onSeek: (ms: number) => void;
  /** Without a video there is no position to pin a comment to. */
  hasVideo?: boolean;
}) {
  const [showResolved, setShowResolved] = useState(false);
  if (query.isPending) return <LoadingState />;
  if (query.isError) return <ErrorState error={query.error} onRetry={() => void query.refetch()} />;
  const all = query.data;
  const open = all.filter((c) => !c.resolved);
  const resolved = all.filter((c) => c.resolved);
  const shown = showResolved ? all : open;
  const active = playing || timeMs > 0 ? activeCommentId(open, timeMs) : null;

  return (
    <div className="flex flex-col gap-2">
      {all.length === 0 && (
        <EmptyState
          icon={<MessageSquare />}
          title="Noch keine Kommentare"
          description={
            hasVideo
              ? 'Video an der Stelle anhalten und „Kommentieren“ tippen – der Zeitpunkt wird mitgespeichert.'
              : '„Kommentieren“ tippen, um Feedback zu geben.'
          }
          className="py-8"
        />
      )}
      {all.length > 0 && open.length === 0 && !showResolved && <p className="py-3 text-center text-sm text-muted">Alle Kommentare sind erledigt.</p>}
      <ul className="flex flex-col gap-2">
        {shown.map((c) => (
          <Thread key={c.id} comment={c} postId={postId} active={c.id === active} follow={playing} canResolve={canResolve} onSeek={onSeek} />
        ))}
      </ul>
      {resolved.length > 0 && (
        <TouchButton variant="ghost" className="h-10 self-center text-sm text-muted" onClick={() => setShowResolved((v) => !v)}>
          {showResolved ? 'Erledigte ausblenden' : `${resolved.length} erledigte anzeigen`}
        </TouchButton>
      )}
    </div>
  );
}

/**
 * The composer docked at the bottom: pinned to the moment the video was paused (can be removed), sends with one tap.
 */
export function CommentComposer({
  postId,
  timeMs,
  hasVideo,
  onClose,
}: {
  postId: string;
  timeMs: number;
  hasVideo: boolean;
  onClose: () => void;
}) {
  const [body, setBody] = useState('');
  const [pinned, setPinned] = useState(hasVideo);
  const [at] = useState(timeMs);
  const invalidate = useInvalidateComments(postId);
  const toast = useToast();
  const send = useMutation({
    mutationFn: () => api.addComment(postId, { body: body.trim(), timecode_ms: pinned ? at : null }),
    onSuccess: () => {
      setBody('');
      invalidate();
      toast.success('Kommentar gesendet');
      onClose();
    },
  });

  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        if (body.trim()) send.mutate();
      }}
    >
      <div className="flex items-center gap-2">
        {hasVideo && (
          <button
            type="button"
            aria-pressed={pinned}
            onClick={() => setPinned((v) => !v)}
            className={cn(
              'h-8 cursor-pointer rounded-full border px-3 font-mono text-sm',
              pinned ? 'border-primary bg-accent-soft text-primary' : 'border-line text-muted line-through',
            )}
            title={pinned ? 'Zeitpunkt entfernen' : 'Zeitpunkt anheften'}
          >
            bei {formatTimecode(at)}
          </button>
        )}
        <span className="text-xs text-muted">{pinned ? 'Kommentar zu dieser Stelle' : 'Kommentar zum ganzen Post'}</span>
      </div>
      <Textarea
        autoFocus
        value={body}
        onChange={(e) => setBody(e.target.value)}
        placeholder="Was soll sich ändern?"
        maxLength={5000}
        className="min-h-20 scroll-mt-[62dvh] scroll-mb-40 rounded-md"
        aria-label="Kommentar"
      />
      <InlineError error={send.error} />
      <div className="flex gap-2">
        <TouchButton variant="ghost" className="flex-1" onClick={onClose}>
          Abbrechen
        </TouchButton>
        <TouchButton type="submit" variant="primary" className="flex-[2]" disabled={!body.trim() || send.isPending}>
          {send.isPending ? <Spinner /> : <Send aria-hidden="true" />}
          Senden
        </TouchButton>
      </div>
    </form>
  );
}
