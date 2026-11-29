import { Textarea } from '@fanout/ui/components/input';
import { Badge } from '@fanout/ui/components/badge';
import { ErrorState, InlineError, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { formatAbsolute, formatDateTime, formatRelative } from '@fanout/ui/format';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Bot, Check, ChevronRight, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { api, ApiError, keys, type Proposal, type ProposalStatus } from '../api';
import { ChannelList, StatusBadge, TouchButton } from '../components/common';
import { Player, seekTo, usePlayback } from '../components/Player';
import { Hints, TopBar } from '../components/Shell';
import { Sheet } from '../components/Sheet';
import { COMMAND_LABEL, proposalPostId } from '../lib';
import { goBack, Link } from '../router';

const STATUS: Record<ProposalStatus, { label: string; tone: 'warning' | 'success' | 'muted' | 'danger' }> = {
  pending: { label: 'Wartet auf Entscheidung', tone: 'warning' },
  approved: { label: 'Angenommen', tone: 'success' },
  rejected: { label: 'Abgelehnt', tone: 'muted' },
  expired: { label: 'Abgelaufen', tone: 'muted' },
  failed: { label: 'Fehlgeschlagen', tone: 'danger' },
};

function PostPreview({ postId }: { postId: string }) {
  const post = useQuery({ queryKey: keys.post(postId), queryFn: () => api.post(postId) });
  const videoRef = useRef<HTMLVideoElement>(null);
  const { timeMs, durationMs } = usePlayback(videoRef, post.data?.media?.id);
  if (post.isPending) return <LoadingState />;
  if (post.isError) return <p className="px-4 py-3 text-sm text-muted">Der betroffene Post ist nicht (mehr) sichtbar.</p>;
  const p = post.data;
  return (
    <div className="flex flex-col">
      <Player post={p} videoRef={videoRef} comments={[]} timeMs={timeMs} durationMs={durationMs} onMarker={(c) => seekTo(videoRef.current, c.timecode_ms ?? 0)} />
      <Link to={`/post/${p.id}`} className="flex items-center gap-3 border-b border-line px-safe py-3 active:bg-surface-raised">
        <div className="min-w-0 flex-1">
          <p className="truncate font-semibold">{p.title || 'Ohne Titel'}</p>
          <div className="mt-1 flex flex-wrap items-center gap-2">
            <StatusBadge status={p.status} />
            <ChannelList channels={p.targets.map((t) => t.channel)} />
          </div>
        </div>
        <span className="flex items-center text-sm text-primary">
          Post & Kommentare
          <ChevronRight aria-hidden="true" className="size-5" />
        </span>
      </Link>
    </div>
  );
}

function DecideSheet({
  proposal,
  mode,
  onOpenChange,
}: {
  proposal: Proposal;
  mode: 'approve' | 'reject' | null;
  onOpenChange: (open: boolean) => void;
}) {
  const [note, setNote] = useState('');
  const queryClient = useQueryClient();
  const toast = useToast();
  const decide = useMutation({
    mutationFn: () => (mode === 'approve' ? api.approveProposal(proposal.id, note.trim()) : api.rejectProposal(proposal.id, note.trim())),
    onSuccess: (updated) => {
      queryClient.setQueryData(keys.proposal(proposal.id), updated);
      void queryClient.invalidateQueries({ queryKey: keys.proposalsAll });
      void queryClient.invalidateQueries({ queryKey: keys.postsAll });
      const postId = proposalPostId(proposal);
      if (postId) void queryClient.invalidateQueries({ queryKey: keys.post(postId) });
      toast.success(mode === 'approve' ? 'Angenommen und ausgeführt' : 'Abgelehnt');
      onOpenChange(false);
      goBack('/');
    },
    onError: () => {
      // A failed approval changes the proposal (status "failed"); show the new state.
      void queryClient.invalidateQueries({ queryKey: keys.proposal(proposal.id) });
    },
  });
  const approve = mode === 'approve';
  return (
    <Sheet
      open={mode !== null}
      onOpenChange={onOpenChange}
      title={approve ? 'Vorschlag annehmen' : 'Vorschlag ablehnen'}
      footer={
        <>
          <TouchButton variant="ghost" className="flex-1" onClick={() => onOpenChange(false)}>
            Abbrechen
          </TouchButton>
          <TouchButton variant={approve ? 'primary' : 'danger-solid'} className="flex-[2]" disabled={decide.isPending} onClick={() => decide.mutate()}>
            {decide.isPending ? <Spinner /> : approve ? <Check aria-hidden="true" /> : <X aria-hidden="true" />}
            {approve ? 'Annehmen' : 'Ablehnen'}
          </TouchButton>
        </>
      }
    >
      <p className="mb-2 text-sm">
        {approve ? 'Die Aktion wird sofort in deinem Namen ausgeführt: ' : 'Die Aktion wird nicht ausgeführt: '}
        <b className="font-semibold">{proposal.summary}</b>
      </p>
      <Textarea
        value={note}
        onChange={(e) => setNote(e.target.value)}
        placeholder="Notiz (optional)"
        maxLength={2000}
        className="min-h-20 rounded-md"
        aria-label="Notiz"
      />
      <InlineError error={decide.error} className="mt-2" />
    </Sheet>
  );
}

export function ProposalScreen({ id }: { id: string }) {
  const proposal = useQuery({ queryKey: keys.proposal(id), queryFn: () => api.proposal(id) });
  const [mode, setMode] = useState<'approve' | 'reject' | null>(null);

  useEffect(() => {
    document.title = 'Vorschlag · Fanout';
  }, []);

  if (proposal.isPending) return <LoadingState className="pt-24" />;
  if (proposal.isError) {
    const gone = proposal.error instanceof ApiError && proposal.error.status === 404;
    return (
      <>
        <TopBar title="Vorschlag" back="/" />
        <ErrorState
          title={gone ? 'Vorschlag nicht gefunden' : 'Laden fehlgeschlagen'}
          error={gone ? null : proposal.error}
          onRetry={gone ? undefined : () => void proposal.refetch()}
          className="pt-16"
        />
      </>
    );
  }

  const p = proposal.data;
  const postId = proposalPostId(p);
  const status = STATUS[p.status];
  const scheduledAt = typeof p.input.scheduled_at === 'string' ? p.input.scheduled_at : null;

  return (
    <>
      <TopBar title="Vorschlag" back="/" />
      <Hints />
      {postId && <PostPreview postId={postId} />}
      <div className="flex flex-col gap-3 px-safe pt-4 pb-32">
        <div className="flex items-start gap-3">
          <span className="grid size-10 shrink-0 place-items-center rounded-md bg-accent-soft text-primary">
            <Bot aria-hidden="true" className="size-5" />
          </span>
          <div className="min-w-0 flex-1">
            <p className="text-lg font-semibold">{p.summary}</p>
            <Badge tone={status.tone} className="mt-1">
              {status.label}
            </Badge>
          </div>
        </div>
        <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 rounded-lg border border-line bg-surface p-3 text-sm">
          <dt className="text-muted">Aktion</dt>
          <dd title={p.command}>{COMMAND_LABEL[p.command] ?? p.summary}</dd>
          {scheduledAt && (
            <>
              <dt className="text-muted">Termin</dt>
              <dd>{formatDateTime(scheduledAt)}</dd>
            </>
          )}
          <dt className="text-muted">Agent von</dt>
          <dd>{p.requested_by_name ?? 'unbekannt'}</dd>
          <dt className="text-muted">Vorgeschlagen</dt>
          <dd title={formatAbsolute(p.created_at)}>{formatRelative(p.created_at)}</dd>
          {p.status === 'pending' && (
            <>
              <dt className="text-muted">Läuft ab</dt>
              <dd title={formatAbsolute(p.expires_at)}>{formatRelative(p.expires_at)}</dd>
            </>
          )}
          {p.decided_by_name && (
            <>
              <dt className="text-muted">Entschieden von</dt>
              <dd>{p.decided_by_name}</dd>
            </>
          )}
        </dl>
        {p.reason && (
          <div className="rounded-lg border border-line bg-surface p-3">
            <p className="mb-1 text-xs font-semibold text-muted">Begründung des Agenten</p>
            <p className="text-[15px] whitespace-pre-wrap">{p.reason}</p>
          </div>
        )}
        {p.decision_note && <p className="text-sm text-muted">Notiz: {p.decision_note}</p>}
        {p.error && <p className="rounded-md bg-danger-soft px-3 py-2 text-sm text-danger">{p.error}</p>}
      </div>

      {p.status === 'pending' && (
        <div className="fixed inset-x-0 bottom-0 z-30 border-t border-line bg-surface/95 pb-safe backdrop-blur-md">
          <div className="mx-auto flex max-w-xl gap-2 px-safe py-2.5">
            <TouchButton variant="danger" className="flex-1" onClick={() => setMode('reject')}>
              <X aria-hidden="true" />
              Ablehnen
            </TouchButton>
            <TouchButton variant="primary" className="flex-1" onClick={() => setMode('approve')}>
              <Check aria-hidden="true" />
              Annehmen
            </TouchButton>
          </div>
        </div>
      )}
      <DecideSheet proposal={p} mode={mode} onOpenChange={(open) => !open && setMode(null)} />
    </>
  );
}
