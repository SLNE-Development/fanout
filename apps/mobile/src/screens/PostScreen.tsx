import { cn } from '@fanout/ui/cn';
import { Chip } from '@fanout/ui/components/chip';
import { Textarea } from '@fanout/ui/components/input';
import { PlatformDot } from '@fanout/ui/components/misc';
import { ErrorState, InlineError, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { formatAbsolute, formatDateTime, formatRelative } from '@fanout/ui/format';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Check, ExternalLink, MessageSquarePlus, Undo2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { api, ApiError, keys, type Post, type Target } from '../api';
import { canApprove, canEdit, useMe } from '../auth';
import { CommentComposer, CommentList } from '../components/Comments';
import { ChannelList, StatusBadge, TouchButton } from '../components/common';
import { Player, seekTo, usePlayback } from '../components/Player';
import { Hints, TopBar } from '../components/Shell';
import { Sheet } from '../components/Sheet';
import { STATUS_LABEL, targetTime } from '../lib';
import { goBack } from '../router';

const TARGET_STATUS: Record<Target['status'], string> = {
  pending: 'Wartet',
  scheduled: 'Geplant',
  uploading: 'Wird hochgeladen',
  processing: 'Wird verarbeitet',
  manual: 'Von Hand posten',
  published: 'Veröffentlicht',
  failed: 'Fehlgeschlagen',
};

/** Title and text a platform will get (its own override, else the post's). */
function TargetCard({ post, target }: { post: Post; target: Target }) {
  const o = target.options;
  const title = target.channel.platform === 'youtube' ? (o.title?.trim() || post.title) : null;
  const text = (o.description ?? '').trim() || post.description;
  const when = targetTime(post, target);
  const tags = Array.isArray(o.tags) ? o.tags : [];
  const firstComment = typeof o.first_comment === 'string' ? o.first_comment.trim() : '';
  return (
    <li className="flex flex-col gap-2 rounded-lg border border-line bg-surface p-3">
      <div className="flex items-center gap-2">
        <PlatformDot platform={target.channel.platform} label={<span className="font-semibold">{target.channel.display_name}</span>} />
        <span className="ml-auto text-xs text-muted">{TARGET_STATUS[target.status]}</span>
      </div>
      <p className="text-sm text-muted" title={when ? formatAbsolute(when) : undefined}>
        {target.published_at ? 'Veröffentlicht' : 'Geplant'}: {when ? formatDateTime(when) : 'noch kein Termin'}
      </p>
      {title && <p className="font-semibold">{title}</p>}
      {text ? (
        <p className="text-[15px] break-words whitespace-pre-wrap">{text}</p>
      ) : (
        <p className="text-sm text-muted italic">Kein Text</p>
      )}
      {tags.length > 0 && (
        <div className="flex flex-wrap gap-1">
          {tags.map((t) => (
            <Chip key={String(t)}>{String(t)}</Chip>
          ))}
        </div>
      )}
      {firstComment && (
        <div className="rounded-md bg-surface-sunken px-3 py-2">
          <p className="mb-0.5 text-xs font-semibold text-muted">
            Erster Kommentar
            {target.first_comment?.status === 'done' && ' · gepostet'}
            {target.first_comment?.status === 'failed' && ' · fehlgeschlagen'}
          </p>
          <p className="text-sm break-words whitespace-pre-wrap">{firstComment}</p>
          {target.first_comment?.status === 'failed' && target.first_comment.error && (
            <p className="mt-1 text-xs text-danger">{target.first_comment.error}</p>
          )}
        </div>
      )}
      {target.error && <p className="text-sm text-danger">{target.error}</p>}
      {target.remote_url && (
        <a href={target.remote_url} target="_blank" rel="noreferrer noopener" className="inline-flex items-center gap-1 text-sm text-primary">
          <ExternalLink aria-hidden="true" className="size-4" />
          Auf der Plattform ansehen
        </a>
      )}
    </li>
  );
}

function RejectSheet({ post, open, onOpenChange }: { post: Post; open: boolean; onOpenChange: (open: boolean) => void }) {
  const [reason, setReason] = useState('');
  const queryClient = useQueryClient();
  const toast = useToast();
  const reject = useMutation({
    mutationFn: () => api.reject(post.id, reason.trim()),
    onSuccess: (updated) => {
      queryClient.setQueryData(keys.post(post.id), updated);
      void queryClient.invalidateQueries({ queryKey: keys.postsAll });
      void queryClient.invalidateQueries({ queryKey: keys.comments(post.id) });
      toast.success('Zurückgewiesen', 'Der Post ist wieder ein Entwurf.');
      onOpenChange(false);
      goBack('/');
    },
  });
  return (
    <Sheet
      open={open}
      onOpenChange={onOpenChange}
      title="Zurückweisen"
      footer={
        <>
          <TouchButton variant="ghost" className="flex-1" onClick={() => onOpenChange(false)}>
            Abbrechen
          </TouchButton>
          <TouchButton variant="danger-solid" className="flex-[2]" disabled={reject.isPending} onClick={() => reject.mutate()}>
            {reject.isPending ? <Spinner /> : <Undo2 aria-hidden="true" />}
            Zurückweisen
          </TouchButton>
        </>
      }
    >
      <p className="mb-2 text-sm text-muted">„{post.title}“ geht als Entwurf zurück an {post.created_by.name}.</p>
      <Textarea
        value={reason}
        onChange={(e) => setReason(e.target.value)}
        placeholder="Begründung (optional) – was fehlt oder soll anders werden?"
        maxLength={2000}
        className="min-h-28 rounded-md"
        aria-label="Begründung"
      />
      <InlineError error={reject.error} className="mt-2" />
    </Sheet>
  );
}

function ApproveSheet({ post, open, onOpenChange }: { post: Post; open: boolean; onOpenChange: (open: boolean) => void }) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const approve = useMutation({
    mutationFn: () => api.approve(post.id),
    onSuccess: (updated) => {
      queryClient.setQueryData(keys.post(post.id), updated);
      void queryClient.invalidateQueries({ queryKey: keys.postsAll });
      toast.success('Freigegeben');
      onOpenChange(false);
      goBack('/');
    },
  });
  const open_comments = post.open_comment_count ?? 0;
  return (
    <Sheet
      open={open}
      onOpenChange={onOpenChange}
      title="Freigeben"
      footer={
        <>
          <TouchButton variant="ghost" className="flex-1" onClick={() => onOpenChange(false)}>
            Abbrechen
          </TouchButton>
          <TouchButton variant="primary" className="flex-[2]" disabled={approve.isPending} onClick={() => approve.mutate()}>
            {approve.isPending ? <Spinner /> : <Check aria-hidden="true" />}
            Freigeben
          </TouchButton>
        </>
      }
    >
      <div className="flex flex-col gap-2 text-sm">
        <p>
          <b className="font-semibold">„{post.title}“</b> wird freigegeben und kann dann geplant und veröffentlicht werden.
        </p>
        <ChannelList channels={post.targets.map((t) => t.channel)} className="text-sm" />
        {open_comments > 0 && (
          <p className="rounded-md bg-warning-soft px-3 py-2 text-warning">
            {open_comments === 1 ? 'Ein Kommentar ist noch offen.' : `${open_comments} Kommentare sind noch offen.`}
          </p>
        )}
        <InlineError error={approve.error} />
      </div>
    </Sheet>
  );
}

type Tab = 'comments' | 'texts';

export function PostScreen({ id }: { id: string }) {
  const me = useMe();
  const post = useQuery({ queryKey: keys.post(id), queryFn: () => api.post(id) });
  const comments = useQuery({ queryKey: keys.comments(id), queryFn: () => api.comments(id), enabled: post.isSuccess });
  const videoRef = useRef<HTMLVideoElement>(null);
  const { timeMs, durationMs, playing } = usePlayback(videoRef, post.data?.media?.id);
  const [tab, setTab] = useState<Tab>('comments');
  const [composing, setComposing] = useState(false);
  const [composeAt, setComposeAt] = useState(0);
  const [rejecting, setRejecting] = useState(false);
  const [approving, setApproving] = useState(false);

  useEffect(() => {
    if (post.data) document.title = `${post.data.title || 'Post'} · Fanout`;
  }, [post.data]);

  if (post.isPending) return <LoadingState className="pt-24" />;
  if (post.isError) {
    const gone = post.error instanceof ApiError && post.error.status === 404;
    return (
      <>
        <TopBar title="Post" back="/" />
        <ErrorState
          title={gone ? 'Post nicht gefunden' : 'Laden fehlgeschlagen'}
          error={gone ? 'Er wurde gelöscht oder ist für dich nicht sichtbar.' : post.error}
          onRetry={gone ? undefined : () => void post.refetch()}
          className="pt-16"
        />
      </>
    );
  }

  const p = post.data;
  const hasVideo = !!p.media?.content_type.startsWith('video/');
  const mayApprove = canApprove(me, p) && (p.status === 'in_review' || p.status === 'draft');
  const mayReject = canApprove(me, p) && p.status === 'in_review';
  const total = comments.data?.length ?? p.comment_count ?? 0;

  function startComment() {
    videoRef.current?.pause();
    setComposeAt(Math.round((videoRef.current?.currentTime ?? 0) * 1000));
    setTab('comments');
    setComposing(true);
  }

  return (
    <>
      <TopBar title={p.title || 'Ohne Titel'} back="/" />
      <Hints />
      {/* The player stays visible while the comments scroll underneath. */}
      <div className="sticky z-20" style={{ top: 'calc(3.25rem + 1px + env(safe-area-inset-top))' }}>
        <Player
          post={p}
          videoRef={videoRef}
          comments={comments.data ?? []}
          timeMs={timeMs}
          durationMs={durationMs}
          onMarker={(c) => seekTo(videoRef.current, c.timecode_ms ?? 0)}
        />
      </div>

      <div className="flex flex-col gap-3 px-safe pt-3 pb-40">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          <StatusBadge status={p.status} />
          <span className="text-xs text-muted">
            von {p.created_by.name} · geändert <span title={formatAbsolute(p.updated_at)}>{formatRelative(p.updated_at)}</span>
          </span>
          {p.campaign && <Chip>{p.campaign}</Chip>}
        </div>

        <div role="tablist" aria-label="Ansicht" className="grid grid-cols-2 gap-1 rounded-md border border-line bg-surface-sunken p-1">
          {(
            [
              ['comments', `Kommentare${total ? ` (${total})` : ''}`],
              ['texts', `Kanäle & Texte (${p.targets.length})`],
            ] as const
          ).map(([value, label]) => (
            <button
              key={value}
              type="button"
              role="tab"
              aria-selected={tab === value}
              onClick={() => setTab(value)}
              className={cn(
                'h-10 cursor-pointer rounded-[5px] text-sm text-muted',
                tab === value && 'bg-surface-raised font-semibold text-text shadow-[0_0_0_1px_var(--line)]',
              )}
            >
              {label}
            </button>
          ))}
        </div>

        {tab === 'comments' ? (
          <CommentList
            postId={p.id}
            query={comments}
            timeMs={timeMs}
            playing={playing}
            canResolve={canEdit(me, p)}
            onSeek={(ms) => seekTo(videoRef.current, ms)}
            hasVideo={hasVideo}
          />
        ) : (
          <div className="flex flex-col gap-2">
            {p.description && (
              <div className="rounded-lg border border-line bg-surface p-3">
                <p className="mb-1 text-xs font-semibold text-muted">Beschreibung (für alle Kanäle)</p>
                <p className="text-[15px] break-words whitespace-pre-wrap">{p.description}</p>
              </div>
            )}
            {p.targets.length === 0 && <p className="py-4 text-center text-sm text-muted">Noch keine Kanäle ausgewählt.</p>}
            <ul className="flex flex-col gap-2">
              {p.targets.map((t) => (
                <TargetCard key={t.id} post={p} target={t} />
              ))}
            </ul>
          </div>
        )}
      </div>

      {/* Actions, docked above the home indicator. */}
      <div className="fixed inset-x-0 bottom-0 z-30 border-t border-line bg-surface/95 pb-safe backdrop-blur-md">
        <div className="mx-auto max-w-xl px-safe py-2.5">
          {composing ? (
            <CommentComposer key={composeAt} postId={p.id} timeMs={composeAt} hasVideo={hasVideo} onClose={() => setComposing(false)} />
          ) : (
            <div className="flex gap-2">
              {/* With review actions next to it there is only room for the icon on a phone. */}
              <TouchButton
                className={mayReject || mayApprove ? 'w-12 shrink-0 px-0' : 'flex-1 px-2'}
                aria-label="Kommentieren"
                title="Kommentieren"
                onClick={startComment}
              >
                <MessageSquarePlus aria-hidden="true" />
                {!(mayReject || mayApprove) && 'Kommentieren'}
              </TouchButton>
              {mayReject && (
                <TouchButton variant="danger" className="flex-1 px-2" onClick={() => setRejecting(true)}>
                  <Undo2 aria-hidden="true" />
                  Zurückweisen
                </TouchButton>
              )}
              {mayApprove && (
                <TouchButton variant="primary" className="flex-1 px-2" onClick={() => setApproving(true)}>
                  <Check aria-hidden="true" />
                  Freigeben
                </TouchButton>
              )}
            </div>
          )}
          {!composing && !mayApprove && p.status !== 'in_review' && (
            <p className="pt-1.5 text-center text-xs text-muted">Status: {STATUS_LABEL[p.status]}</p>
          )}
        </div>
      </div>

      <RejectSheet post={p} open={rejecting} onOpenChange={setRejecting} />
      <ApproveSheet post={p} open={approving} onOpenChange={setApproving} />
    </>
  );
}
