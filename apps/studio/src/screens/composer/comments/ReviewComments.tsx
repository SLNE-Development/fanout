/**
 * "Kommentare" tab of the composer dock: review feedback, optionally pinned to a position of the video.
 * A timecode chip jumps the preview player there; new comments can take the player's current position.
 */
import { formatRelative, formatAbsolute } from '@fanout/ui/format';
import { ActionMenu } from '@fanout/ui/components/action-menu';
import { Button } from '@fanout/ui/components/button';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { useConfirm } from '@fanout/ui/components/confirm';
import { Textarea } from '@fanout/ui/components/input';
import { Segmented } from '@fanout/ui/components/misc';
import { EmptyState, ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { useMutation, useQuery } from '@tanstack/react-query';
import { Check, Clock, Ellipsis, MessageSquare, Pencil, Reply, RotateCcw, Send, Trash2 } from 'lucide-react';
import { useEffect, useState, useSyncExternalStore } from 'react';
import { formatTimecode, initials } from '../../../lib/format';
import type { Me, Post } from '../../../lib/hub';
import { planning, planningKeys, REVIEW_COMMENT_MAX, type ReviewComment } from '../../../lib/hub/planning';
import { canEditPost, canOnPost } from '../../../lib/permissions';
import { hasPreviewPlayer, previewTimeMs, seekPreview, subscribePreview } from '../../../lib/playerBus';
import { invalidatePosts, queryClient } from '../../../lib/query';

/** Unresolved top-level comments (for the tab badge). */
export function useOpenReviewCount(postId: string, fallback?: number): number {
  const q = useQuery({ queryKey: planningKeys.comments(postId), queryFn: () => planning.comments(postId), staleTime: 30_000 });
  return q.data ? q.data.filter((c) => !c.resolved).length : (fallback ?? 0);
}

function usePlayerPresent() {
  return useSyncExternalStore(subscribePreview, hasPreviewPlayer);
}

function TimecodeChip({ ms, onSeek }: { ms: number; onSeek: (ms: number) => void }) {
  return (
    <button
      type="button"
      onClick={() => onSeek(ms)}
      title="Zu dieser Stelle im Video springen"
      className="inline-flex h-5 shrink-0 cursor-pointer items-center gap-1 rounded-full border border-primary bg-accent-soft px-1.5 font-mono text-[11px] text-primary hover:brightness-95"
    >
      <Clock aria-hidden="true" className="size-3" />
      {formatTimecode(ms)}
    </button>
  );
}

function Composer({
  placeholder,
  withTime,
  busy,
  onSubmit,
  onCancel,
  initial = '',
  submitLabel = 'Senden',
}: {
  placeholder: string;
  withTime: boolean;
  busy: boolean;
  onSubmit: (body: string, timecode: number | null) => Promise<unknown>;
  onCancel?: () => void;
  initial?: string;
  submitLabel?: string;
}) {
  const [body, setBody] = useState(initial);
  const [pin, setPin] = useState(true);
  const player = usePlayerPresent();
  const [now, setNow] = useState<number | null>(previewTimeMs());

  // Refresh the shown position while the composer box is open.
  useEffect(() => {
    if (!withTime) return;
    const t = setInterval(() => setNow(previewTimeMs()), 500);
    return () => clearInterval(t);
  }, [withTime]);

  const submit = async () => {
    const text = body.trim();
    if (!text) return;
    await onSubmit(text, withTime && pin && now !== null ? now : null);
    setBody('');
  };

  return (
    <div className="flex flex-col gap-1.5">
      <Textarea
        rows={2}
        value={body}
        maxLength={REVIEW_COMMENT_MAX}
        placeholder={placeholder}
        aria-label={placeholder}
        onChange={(e) => setBody(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
            e.preventDefault();
            void submit();
          }
        }}
      />
      <div className="flex items-center gap-2">
        {withTime && (
          <label className={cn('flex items-center gap-1.5 text-xs', !player && 'text-muted')} title={player ? undefined : 'Erst die Videovorschau laden, dann wird die Stelle übernommen.'}>
            <Checkbox checked={pin && player && now !== null} disabled={!player} onCheckedChange={(v) => setPin(!!v)} />
            {player && now !== null ? `Bei ${formatTimecode(now)} anheften` : 'Ohne Stelle im Video'}
          </label>
        )}
        <span className="ml-auto flex gap-1.5">
          {onCancel && (
            <Button size="sm" onClick={onCancel}>
              Abbrechen
            </Button>
          )}
          <Button size="sm" variant="primary" disabled={!body.trim() || busy} onClick={() => void submit()}>
            {busy ? <Spinner /> : <Send />}
            {submitLabel}
          </Button>
        </span>
      </div>
    </div>
  );
}

function CommentItem({
  post,
  comment,
  me,
  canResolve,
  reply,
  onSeek,
}: {
  post: Post;
  comment: ReviewComment;
  me: Me;
  canResolve: boolean;
  reply?: boolean;
  onSeek: (ms: number) => void;
}) {
  const { fail } = useToast();
  const confirm = useConfirm();
  const [editing, setEditing] = useState(false);
  const [replying, setReplying] = useState(false);
  const own = comment.author?.id === me.id;
  const canDelete = own || canOnPost(me, 'post.edit.any', post, post.targets.map((t) => t.channel.id));
  const refresh = () => {
    void queryClient.invalidateQueries({ queryKey: planningKeys.comments(post.id) });
    invalidatePosts(post.id);
  };

  const edit = useMutation({
    mutationFn: (body: string) => planning.editComment(post.id, comment.id, { body }),
    onSuccess: () => {
      setEditing(false);
      refresh();
    },
    onError: (err) => fail('Kommentar nicht gespeichert', err),
  });
  const answer = useMutation({
    mutationFn: (body: string) => planning.addComment(post.id, { body, parent_id: comment.id }),
    onSuccess: () => {
      setReplying(false);
      refresh();
    },
    onError: (err) => fail('Antwort nicht gesendet', err),
  });
  const resolve = useMutation({
    mutationFn: (resolved: boolean) => planning.resolveComment(post.id, comment.id, resolved),
    onSuccess: refresh,
    onError: (err) => fail('Status nicht geändert', err),
  });

  const remove = () =>
    void confirm({
      title: reply ? 'Antwort löschen?' : 'Kommentar löschen?',
      description: reply ? undefined : 'Antworten auf diesen Kommentar werden mitgelöscht.',
      confirmLabel: 'Löschen',
      danger: true,
      onConfirm: async () => {
        await planning.deleteComment(post.id, comment.id);
        refresh();
      },
    });

  const menu = [
    ...(own ? [{ label: 'Bearbeiten', icon: <Pencil />, onSelect: () => setEditing(true) }] : []),
    ...(canDelete ? [{ label: 'Löschen', icon: <Trash2 />, danger: true, onSelect: remove }] : []),
  ];

  return (
    <div className={cn('flex flex-col gap-1.5', reply && 'border-l-2 border-line pl-2.5')}>
      <div className="flex min-w-0 items-center gap-2">
        <span aria-hidden="true" className="grid size-5.5 shrink-0 place-items-center rounded-full border border-line bg-surface-raised text-[10px] font-semibold">
          {initials(comment.author?.name ?? '?')}
        </span>
        <span className="min-w-0 truncate text-xs font-semibold">{comment.author?.name ?? 'Gelöschte Person'}</span>
        <span className="shrink-0 text-micro text-muted" title={formatAbsolute(comment.created_at)}>
          {formatRelative(comment.created_at)}
          {comment.edited_at && ' · bearbeitet'}
        </span>
        {menu.length > 0 && (
          <span className="ml-auto">
            <ActionMenu label="Kommentar-Aktionen" trigger={<Ellipsis />} items={menu} triggerClassName="size-6" />
          </span>
        )}
      </div>
      {editing ? (
        <Composer
          placeholder="Kommentar bearbeiten"
          withTime={false}
          initial={comment.body}
          busy={edit.isPending}
          submitLabel="Speichern"
          onCancel={() => setEditing(false)}
          onSubmit={(body) => edit.mutateAsync(body)}
        />
      ) : (
        <p className={cn('text-ui break-words whitespace-pre-wrap', comment.resolved && 'text-muted')}>
          {comment.timecode_ms !== null && (
            <>
              <TimecodeChip ms={comment.timecode_ms} onSeek={onSeek} />{' '}
            </>
          )}
          {comment.body}
        </p>
      )}
      {!reply && !editing && (
        <div className="flex flex-wrap items-center gap-1">
          <Button size="sm" variant="ghost" onClick={() => setReplying((r) => !r)}>
            <Reply />
            Antworten
          </Button>
          {canResolve && (
            <Button size="sm" variant="ghost" disabled={resolve.isPending} onClick={() => resolve.mutate(!comment.resolved)}>
              {comment.resolved ? <RotateCcw /> : <Check />}
              {comment.resolved ? 'Wieder öffnen' : 'Erledigt'}
            </Button>
          )}
          {comment.resolved && comment.resolved_by && <span className="text-micro text-muted">erledigt von {comment.resolved_by.name}</span>}
        </div>
      )}
      {(comment.replies ?? []).map((r) => (
        <CommentItem key={r.id} post={post} comment={r} me={me} canResolve={false} reply onSeek={onSeek} />
      ))}
      {replying && (
        <Composer placeholder="Antwort schreiben" withTime={false} busy={answer.isPending} onCancel={() => setReplying(false)} onSubmit={(body) => answer.mutateAsync(body)} />
      )}
    </div>
  );
}

export function ReviewComments({ post, me, onNeedPlayer }: { post: Post; me: Me; onNeedPlayer: () => void }) {
  const { fail, toast } = useToast();
  const [filter, setFilter] = useState<'open' | 'all'>('open');
  const comments = useQuery({ queryKey: planningKeys.comments(post.id), queryFn: () => planning.comments(post.id), refetchInterval: 30_000 });
  const canResolve = canEditPost(me, post);
  const hasVideo = (post.kind ?? 'video') === 'video' && !!post.media;

  const add = useMutation({
    mutationFn: (input: { body: string; timecode_ms: number | null }) => planning.addComment(post.id, input),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: planningKeys.comments(post.id) });
      invalidatePosts(post.id);
    },
    onError: (err) => fail('Kommentar nicht gesendet', err),
  });

  const seek = (ms: number) => {
    if (!seekPreview(ms)) {
      onNeedPlayer();
      toast({ tone: 'info', title: 'Vorschau wird geladen', description: `Danach springt das Video zu ${formatTimecode(ms)}.` });
    }
  };

  const list = comments.data ?? [];
  const shown = filter === 'open' ? list.filter((c) => !c.resolved) : list;
  const openCount = list.filter((c) => !c.resolved).length;

  return (
    <div className="flex flex-col gap-3 p-3.5">
      <Composer
        placeholder="Kommentar schreiben (Strg+Enter sendet)"
        withTime={hasVideo}
        busy={add.isPending}
        onSubmit={(body, timecode_ms) => add.mutateAsync({ body, timecode_ms })}
      />
      <div className="flex items-center justify-between gap-2">
        <Segmented
          name="review-filter"
          label="Kommentare filtern"
          value={filter}
          onChange={setFilter}
          options={[
            { value: 'open', label: `Offen (${openCount})` },
            { value: 'all', label: `Alle (${list.length})` },
          ]}
        />
      </div>
      {comments.isPending ? (
        <LoadingState label="Kommentare werden geladen…" />
      ) : comments.isError && !comments.data ? (
        <ErrorState error={comments.error} onRetry={() => void comments.refetch()} title="Kommentare konnten nicht geladen werden" />
      ) : shown.length === 0 ? (
        <EmptyState
          icon={<MessageSquare />}
          title={list.length === 0 ? 'Noch keine Kommentare' : 'Alles erledigt'}
          description={list.length === 0 ? 'Feedback fürs Team – auf Wunsch an eine Stelle im Video geheftet.' : 'Es gibt keine offenen Kommentare.'}
          className="py-6"
        />
      ) : (
        <ul className="m-0 flex list-none flex-col gap-3 p-0" aria-label="Kommentare">
          {shown.map((c) => (
            <li key={c.id} className={cn('rounded-sm border border-line p-2.5', c.resolved && 'opacity-75')}>
              <CommentItem post={post} comment={c} me={me} canResolve={canResolve} onSeek={seek} />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
