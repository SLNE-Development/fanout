import { cn } from '@fanout/ui/cn';
import { ToggleChip } from '@fanout/ui/components/chip';
import { PlatformDot } from '@fanout/ui/components/misc';
import { EmptyState, ErrorState, Skeleton } from '@fanout/ui/components/state';
import { useQueries, useQuery } from '@tanstack/react-query';
import { Layers } from 'lucide-react';
import { useEffect } from 'react';
import { api, keys, type Post, type PostStatus } from '../api';
import { PostCard } from '../components/PostCard';
import { AccountButton, Hints, TopBar } from '../components/Shell';
import { postTime } from '../lib';
import { setSearchParams, useLocation } from '../router';

type Group = 'drafts' | 'planned' | 'published';

const GROUPS: { value: Group; label: string; statuses: PostStatus[]; empty: string }[] = [
  { value: 'drafts', label: 'Entwürfe', statuses: ['draft'], empty: 'Gerade liegen keine Entwürfe bereit.' },
  { value: 'planned', label: 'Freigegeben & geplant', statuses: ['approved', 'scheduled', 'publishing'], empty: 'Nichts freigegeben oder geplant.' },
  { value: 'published', label: 'Zuletzt hochgeladen', statuses: ['published', 'partially_failed', 'failed'], empty: 'Noch nichts veröffentlicht.' },
];

function sortPosts(group: Group, posts: Post[]): Post[] {
  const copy = [...posts];
  if (group === 'drafts') return copy.sort((a, b) => b.updated_at.localeCompare(a.updated_at));
  if (group === 'planned') return copy.sort((a, b) => (postTime(a) ?? '9').localeCompare(postTime(b) ?? '9'));
  return copy.sort((a, b) => (postTime(b) ?? '').localeCompare(postTime(a) ?? '')).slice(0, 50);
}

/** "Was die anderen vorbereitet haben": drafts (also those agents created), planned and recently published posts. */
export function BrowseScreen() {
  const { search } = useLocation();
  const group = (GROUPS.find((g) => g.value === search.get('ansicht'))?.value ?? 'drafts') as Group;
  const channel = search.get('kanal');
  const def = GROUPS.find((g) => g.value === group) ?? GROUPS[0]!;

  useEffect(() => {
    document.title = 'Vorbereitet · Fanout';
  }, []);

  const channels = useQuery({ queryKey: keys.channels, queryFn: api.channels, staleTime: 5 * 60_000 });
  const results = useQueries({
    queries: def.statuses.map((status) => ({ queryKey: keys.posts(status), queryFn: () => api.posts({ status }) })),
  });
  const pending = results.some((r) => r.isPending);
  const failed = results.find((r) => r.isError);
  const all = sortPosts(group, results.flatMap((r) => r.data ?? []));
  const posts = channel ? all.filter((p) => p.targets.some((t) => t.channel.id === channel)) : all;

  return (
    <>
      <TopBar title="Vorbereitet" actions={<AccountButton />} />
      <Hints />
      <div className="sticky z-20 flex flex-col gap-2 border-b border-line bg-canvas/95 py-2.5 backdrop-blur-md" style={{ top: 'calc(3.25rem + 1px + env(safe-area-inset-top))' }}>
        <p className="px-safe text-sm text-muted">Was die anderen vorbereitet haben</p>
        <div role="tablist" aria-label="Ansicht" className="flex gap-1 overflow-x-auto px-safe [scrollbar-width:none]">
          {GROUPS.map((g) => (
            <button
              key={g.value}
              type="button"
              role="tab"
              aria-selected={g.value === group}
              onClick={() => setSearchParams({ ansicht: g.value === 'drafts' ? null : g.value })}
              className={cn(
                'h-9 shrink-0 cursor-pointer rounded-full border px-3.5 text-sm whitespace-nowrap',
                g.value === group ? 'border-primary bg-accent-soft font-semibold text-primary' : 'border-line text-muted',
              )}
            >
              {g.label}
            </button>
          ))}
        </div>
        {(channels.data?.length ?? 0) > 1 && (
          <div className="flex gap-1.5 overflow-x-auto px-safe [scrollbar-width:none]" aria-label="Nach Kanal filtern">
            <ToggleChip pressed={!channel} onClick={() => setSearchParams({ kanal: null })} className="h-8 shrink-0 px-3 text-sm">
              Alle Kanäle
            </ToggleChip>
            {channels.data?.map((c) => (
              <ToggleChip
                key={c.id}
                pressed={channel === c.id}
                onClick={() => setSearchParams({ kanal: channel === c.id ? null : c.id })}
                className="h-8 shrink-0 px-3 text-sm"
              >
                <PlatformDot platform={c.platform} label={c.display_name} />
              </ToggleChip>
            ))}
          </div>
        )}
      </div>

      <main className="flex flex-col gap-2 px-safe py-3">
        {pending && (
          <>
            <Skeleton className="h-[7.25rem] rounded-lg" />
            <Skeleton className="h-[7.25rem] rounded-lg" />
            <Skeleton className="h-[7.25rem] rounded-lg" />
          </>
        )}
        {failed && <ErrorState error={failed.error} onRetry={() => results.forEach((r) => void r.refetch())} />}
        {!pending && !failed && posts.length === 0 && (
          <EmptyState icon={<Layers />} title={channel ? 'Nichts für diesen Kanal' : def.empty} className="pt-12" />
        )}
        {!pending &&
          posts.map((post) => <PostCard key={post.id} post={post} showStatus={group !== 'drafts'} />)}
      </main>
    </>
  );
}
