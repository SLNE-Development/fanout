import { Badge, type BadgeTone } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody } from '@fanout/ui/components/card';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Textarea } from '@fanout/ui/components/input';
import { EmptyState, Segmented } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { RelativeTime } from '@fanout/ui/components/time';
import { useToast } from '@fanout/ui/components/toast';
import { useMutation, useQuery } from '@tanstack/react-query';
import { Bot, Check, Inbox, X } from 'lucide-react';
import { useId, useState } from 'react';
import { Main } from '../components/Shell';
import { agentKeys, agents, COMMAND_LABELS, PROPOSAL_STATUS_LABELS, type Proposal, type ProposalStatus } from '../lib/agents';
import { queryClient, invalidatePosts } from '../lib/query';
import { useSession } from '../lib/session';

type Filter = 'pending' | 'decided' | 'all';

const STATUS_TONE: Record<ProposalStatus, BadgeTone> = {
  pending: 'accent',
  approved: 'success',
  rejected: 'muted',
  expired: 'muted',
  failed: 'danger',
};

/** Pending proposals for the badge in the activity bar (shared query with the inbox). */
export function usePendingProposals() {
  return useQuery({
    queryKey: agentKeys.proposals({ status: 'pending' }),
    queryFn: () => agents.proposals({ status: 'pending' }),
    refetchInterval: 60_000,
    retry: false,
  });
}

/** Inbox for the approval gate: what Claude or other agents want to do, approve or reject with a note. */
export function Proposals() {
  const [filter, setFilter] = useState<Filter>('pending');
  const pending = usePendingProposals();
  const all = useQuery({ queryKey: agentKeys.proposals({}), queryFn: () => agents.proposals(), enabled: filter !== 'pending' });
  const query = filter === 'pending' ? pending : all;
  const list = (query.data ?? []).filter((p) => (filter === 'decided' ? p.status !== 'pending' : true));
  const [deciding, setDeciding] = useState<{ proposal: Proposal; approve: boolean } | null>(null);

  return (
    <Main label="Vorschläge">
      <div className="flex max-w-[860px] flex-col gap-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h1 className="text-xl font-semibold">Vorschläge</h1>
          <Segmented
            name="proposal-filter"
            label="Anzeigen"
            value={filter}
            onChange={setFilter}
            options={[
              { value: 'pending', label: `Offen${pending.data ? ` (${pending.data.length})` : ''}` },
              { value: 'decided', label: 'Entschieden' },
              { value: 'all', label: 'Alle' },
            ]}
          />
        </div>
        <p className="m-0 text-xs text-muted">
          Wenn Claude oder ein anderer Agent etwas freigeben, planen, veröffentlichen oder löschen möchte, landet es hier. Erst deine Freigabe führt es
          aus – mit deinen Rechten.
        </p>
        {query.isPending ? (
          <LoadingState />
        ) : query.isError ? (
          <ErrorState error={query.error} onRetry={() => void query.refetch()} />
        ) : list.length === 0 ? (
          <Card>
            <EmptyState
              icon={<Inbox />}
              title={filter === 'pending' ? 'Keine offenen Vorschläge' : 'Noch nichts entschieden'}
              description="Verbinde Claude unter Einstellungen → Claude verbinden."
            />
          </Card>
        ) : (
          list.map((p) => <ProposalCard key={p.id} proposal={p} onDecide={(approve) => setDeciding({ proposal: p, approve })} />)
        )}
      </div>
      {deciding && <DecisionDialog key={deciding.proposal.id + String(deciding.approve)} {...deciding} onClose={() => setDeciding(null)} />}
    </Main>
  );
}

function ProposalCard({ proposal: p, onDecide }: { proposal: Proposal; onDecide: (approve: boolean) => void }) {
  const { me } = useSession();
  const own = p.requested_by === me.id;
  return (
    <Card>
      <CardBody className="flex flex-col gap-2.5">
        <div className="flex items-start gap-3">
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <span className="font-semibold">{p.summary}</span>
            <span className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted">
              <Badge tone={STATUS_TONE[p.status]}>{PROPOSAL_STATUS_LABELS[p.status]}</Badge>
              <span title={p.command}>{COMMAND_LABELS[p.command] ?? 'Aktion'}</span>
              <span aria-hidden="true">·</span>
              <span className="flex items-center gap-1">
                <Bot aria-hidden="true" className="size-3.5" />
                Agent von {own ? 'dir' : (p.requested_by_name ?? 'unbekannt')}
              </span>
              <span aria-hidden="true">·</span>
              <span>
                <RelativeTime value={p.created_at} />
              </span>
              {p.status === 'pending' && (
                <span>
                  · läuft ab <RelativeTime value={p.expires_at} />
                </span>
              )}
            </span>
          </div>
          {p.status === 'pending' && (
            <div className="flex shrink-0 gap-1.5">
              <Button variant="danger" onClick={() => onDecide(false)}>
                <X />
                Ablehnen
              </Button>
              <Button variant="primary" onClick={() => onDecide(true)}>
                <Check />
                Freigeben
              </Button>
            </div>
          )}
        </div>
        {p.reason && (
          <p className="m-0 rounded-sm bg-surface-sunken px-2.5 py-2 text-ui">
            <span className="text-xs font-semibold text-muted">Begründung: </span>
            {p.reason}
          </p>
        )}
        {p.status !== 'pending' && p.decided_at && (
          <p className="m-0 text-xs text-muted">
            {PROPOSAL_STATUS_LABELS[p.status]} {p.decided_by_name ? `von ${p.decided_by_name} ` : ''}
            <RelativeTime value={p.decided_at} />
            {p.decision_note ? ` – „${p.decision_note}“` : ''}
          </p>
        )}
        {p.error && (
          <Notice tone="danger" title="Ausführung fehlgeschlagen">
            {p.error}
          </Notice>
        )}
        <details className="text-xs text-muted">
          <summary className="cursor-pointer select-none">Details</summary>
          <pre className="mt-1.5 overflow-x-auto rounded-sm bg-surface-sunken p-2 font-mono text-micro">{JSON.stringify(p.input, null, 2)}</pre>
        </details>
      </CardBody>
    </Card>
  );
}

function DecisionDialog({ proposal, approve, onClose }: { proposal: Proposal; approve: boolean; onClose: () => void }) {
  const [note, setNote] = useState('');
  const noteId = useId();
  const { toast } = useToast();
  const decide = useMutation({
    mutationFn: () => (approve ? agents.approveProposal(proposal.id, note.trim() || undefined) : agents.rejectProposal(proposal.id, note.trim() || undefined)),
    onSuccess: (p) => {
      void queryClient.invalidateQueries({ queryKey: agentKeys.allProposals });
      invalidatePosts();
      toast({
        tone: p.status === 'failed' ? 'error' : 'success',
        title: p.status === 'approved' ? 'Freigegeben und ausgeführt' : p.status === 'rejected' ? 'Abgelehnt' : 'Nicht ausgeführt',
        description: p.error ?? p.summary,
      });
      onClose();
    },
    onError: () => void queryClient.invalidateQueries({ queryKey: agentKeys.allProposals }),
  });

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={approve ? 'Vorschlag freigeben?' : 'Vorschlag ablehnen?'}
      description={proposal.summary}
      footer={
        <>
          <Button onClick={onClose}>Abbrechen</Button>
          <Button variant={approve ? 'primary' : 'danger'} disabled={decide.isPending} onClick={() => decide.mutate()}>
            {decide.isPending && <Spinner />}
            {approve ? 'Freigeben und ausführen' : 'Ablehnen'}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {approve && <p className="m-0 text-ui">Die Aktion wird sofort mit deinen Rechten ausgeführt.</p>}
        <Field label="Notiz (optional)" htmlFor={noteId} help="Sieht der Agent, z. B. warum abgelehnt wurde.">
          <Textarea id={noteId} rows={3} value={note} onChange={(e) => setNote(e.target.value)} />
        </Field>
        {decide.isError && (
          <Notice tone="danger" role="alert">
            {decide.error instanceof Error ? decide.error.message : 'Fehlgeschlagen.'}
          </Notice>
        )}
      </div>
    </Dialog>
  );
}
