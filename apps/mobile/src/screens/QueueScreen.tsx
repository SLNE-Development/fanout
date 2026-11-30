import { EmptyState, ErrorState, Skeleton } from '@fanout/ui/components/state';
import { formatAbsolute, formatRelative } from '@fanout/ui/format';
import { useQuery } from '@tanstack/react-query';
import { Bot, CircleCheckBig, RefreshCw } from 'lucide-react';
import { useEffect } from 'react';
import { api, keys, type Proposal } from '../api';
import { ManualTaskCard } from '../components/ManualTaskCard';
import { PostCard } from '../components/PostCard';
import { AccountButton, Hints, TopBar } from '../components/Shell';
import { COMMAND_LABEL } from '../lib';
import { Link } from '../router';

function ProposalCard({ proposal }: { proposal: Proposal }) {
  return (
    <Link to={`/vorschlag/${proposal.id}`} className="flex gap-3 rounded-lg border border-line bg-surface p-3 active:bg-surface-raised">
      <span className="grid size-10 shrink-0 place-items-center rounded-md bg-accent-soft text-primary">
        <Bot aria-hidden="true" className="size-5" />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <p className="line-clamp-2 font-semibold">{proposal.summary}</p>
        {proposal.reason && <p className="line-clamp-2 text-sm text-muted">„{proposal.reason}“</p>}
        <p className="text-xs text-muted">
          <span title={proposal.command}>{COMMAND_LABEL[proposal.command] ?? 'Aktion'}</span> · Agent von {proposal.requested_by_name ?? 'unbekannt'} ·{' '}
          <span title={formatAbsolute(proposal.created_at)}>{formatRelative(proposal.created_at)}</span>
        </p>
      </div>
    </Link>
  );
}

function ListSkeleton() {
  return (
    <div className="flex flex-col gap-2">
      <Skeleton className="h-[7.25rem] rounded-lg" />
      <Skeleton className="h-[7.25rem] rounded-lg" />
    </div>
  );
}

export function QueueScreen() {
  useEffect(() => {
    document.title = 'Freigaben · Fanout';
  }, []);
  const posts = useQuery({ queryKey: keys.posts('in_review'), queryFn: () => api.posts({ status: 'in_review' }) });
  const proposals = useQuery({ queryKey: keys.proposals('pending'), queryFn: () => api.proposals('pending') });
  const tasks = useQuery({ queryKey: keys.manualTasks, queryFn: () => api.manualTasks('open') });
  const refreshing = posts.isFetching || proposals.isFetching || tasks.isFetching;

  const reviewPosts = [...(posts.data ?? [])].sort((a, b) => (a.scheduled_at ?? '9').localeCompare(b.scheduled_at ?? '9'));
  const openTasks = tasks.data ?? [];
  const nothing = posts.isSuccess && proposals.isSuccess && reviewPosts.length === 0 && proposals.data.length === 0 && openTasks.length === 0;

  return (
    <>
      <TopBar
        title="Freigaben"
        actions={
          <>
            <button
              type="button"
              aria-label="Aktualisieren"
              onClick={() => {
                void posts.refetch();
                void proposals.refetch();
                void tasks.refetch();
              }}
              className="grid size-11 cursor-pointer place-items-center rounded-md text-muted hover:bg-surface-raised"
            >
              <RefreshCw className={refreshing ? 'size-5 animate-spin' : 'size-5'} />
            </button>
            <AccountButton />
          </>
        }
      />
      <Hints install />
      <main className="flex flex-col gap-6 px-safe py-4">
        {nothing && (
          <EmptyState
            icon={<CircleCheckBig />}
            title="Alles erledigt"
            description="Gerade wartet nichts auf deine Freigabe. Neue Posts und Vorschläge erscheinen hier."
            className="pt-16"
          />
        )}

        {openTasks.length > 0 && (
          <section aria-labelledby="queue-tasks" className="flex flex-col gap-2">
            <h2 id="queue-tasks" className="text-sm font-semibold text-muted">
              Zu erledigen ({openTasks.length})
            </h2>
            {openTasks.map((t) => (
              <ManualTaskCard key={t.id} task={t} />
            ))}
          </section>
        )}

        {!nothing && (
          <section aria-labelledby="queue-posts" className="flex flex-col gap-2">
            <h2 id="queue-posts" className="text-sm font-semibold text-muted">
              Posts zur Freigabe{posts.data ? ` (${reviewPosts.length})` : ''}
            </h2>
            {posts.isPending && <ListSkeleton />}
            {posts.isError && <ErrorState error={posts.error} onRetry={() => void posts.refetch()} />}
            {posts.isSuccess && reviewPosts.length === 0 && <p className="text-sm text-muted">Keine Posts eingereicht.</p>}
            {reviewPosts.map((post) => (
              <PostCard key={post.id} post={post} />
            ))}
          </section>
        )}

        {!nothing && (proposals.isPending || proposals.isError || (proposals.data?.length ?? 0) > 0) && (
          <section aria-labelledby="queue-proposals" className="flex flex-col gap-2">
            <h2 id="queue-proposals" className="text-sm font-semibold text-muted">
              Vorschläge von Agenten{proposals.data ? ` (${proposals.data.length})` : ''}
            </h2>
            {proposals.isPending && <ListSkeleton />}
            {proposals.isError && <ErrorState error={proposals.error} onRetry={() => void proposals.refetch()} />}
            {proposals.data?.map((p) => (
              <ProposalCard key={p.id} proposal={p} />
            ))}
          </section>
        )}
      </main>
    </>
  );
}
