import { formatAbsolute, formatTime } from '@fanout/ui/format';
import { ToggleChip } from '@fanout/ui/components/chip';
import { ErrorState, LoadingState } from '@fanout/ui/components/state';
import { Badge } from '@fanout/ui/components/badge';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { EmptyState, PLATFORM_LABEL, SectionLabel } from '@fanout/ui/components/misc';
import { Select } from '@fanout/ui/components/select';
import { TabPanel, Tabs } from '@fanout/ui/components/tabs';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { Folder, Inbox, LayoutGrid, MessageSquare, Upload } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { PostThumb } from '../components/PostThumb';
import { Dock, Main, Sidebar } from '../components/Shell';
import { UploadList } from '../components/UploadList';
import { ChannelLabel, NavRow, PanelHeader, PlatformIcon, Refreshing, SearchField, StatusBadge } from '../components/ui';
import { POST_STATUS, TARGET_STATUS, VIDEO_EXTENSIONS, VIDEO_FORMATS_LABEL } from '../lib/constants';
import { useFileDrop } from '../lib/fileDrop';
import { formatWhen, relativeDay } from '../lib/format';
import { hub, PLATFORMS, type Channel, type Post, type PostStatus } from '../lib/hub';
import { fileExt } from '../lib/media';
import { useNewPost } from '../lib/newPost';
import { canAnywhere } from '../lib/permissions';
import { effectiveTime, isActive, targetTime } from '../lib/posts';
import { keys } from '../lib/query';
import { useRouter } from '../lib/router';
import { useSession } from '../lib/session';
import { useToast } from '@fanout/ui/components/toast';
import { useDebounced } from '../lib/useDebounced';

type StatusFilter = 'all' | 'draft' | 'review' | 'approved' | 'scheduled' | 'live' | 'error';
const STATUS_FILTERS: { value: StatusFilter; label: string; match: PostStatus[] }[] = [
  { value: 'all', label: 'Alle', match: [] },
  { value: 'draft', label: 'Entwürfe', match: ['draft'] },
  { value: 'review', label: POST_STATUS.in_review.label, match: ['in_review'] },
  { value: 'approved', label: POST_STATUS.approved.label, match: ['approved'] },
  { value: 'scheduled', label: POST_STATUS.scheduled.label, match: ['scheduled', 'publishing'] },
  { value: 'live', label: POST_STATUS.published.label, match: ['published'] },
  { value: 'error', label: POST_STATUS.failed.label, match: ['failed', 'partially_failed'] },
];

type Sort = 'updated' | 'created' | 'schedule' | 'title';
const SORTS: { value: Sort; label: string }[] = [
  { value: 'updated', label: 'Zuletzt bearbeitet' },
  { value: 'created', label: 'Neueste zuerst' },
  { value: 'schedule', label: 'Nach Termin' },
  { value: 'title', label: 'Titel A–Z' },
];

function sortPosts(posts: Post[], sort: Sort): Post[] {
  const list = [...posts];
  const time = (s: string | null) => (s ? new Date(s).getTime() : Number.POSITIVE_INFINITY);
  switch (sort) {
    case 'updated':
      return list.sort((a, b) => b.updated_at.localeCompare(a.updated_at));
    case 'created':
      return list.sort((a, b) => b.created_at.localeCompare(a.created_at));
    case 'schedule':
      return list.sort((a, b) => time(effectiveTime(a)) - time(effectiveTime(b)));
    case 'title':
      return list.sort((a, b) => a.title.localeCompare(b.title, 'de'));
  }
}

export function Library() {
  const { me } = useSession();
  const { route, navigate } = useRouter();
  const newPost = useNewPost();
  const { toast } = useToast();
  const [query, setQuery] = useState('');
  const q = useDebounced(query.trim(), 250);
  const [status, setStatus] = useState<StatusFilter>('all');
  const [campaign, setCampaign] = useState<string | null>(null);
  const [hiddenChannels, setHiddenChannels] = useState<Set<string>>(new Set());
  const [sort, setSort] = useState<Sort>('updated');
  const [dockTab, setDockTab] = useState<'uploads' | 'next'>('uploads');
  const canCreate = canAnywhere(me, 'post.create');

  const posts = useQuery({
    queryKey: keys.posts({ campaign, q }),
    queryFn: () => hub.posts({ campaign: campaign ?? undefined, q: q || undefined }),
    refetchInterval: (query) => (query.state.data?.some(isActive) ? 10_000 : 60_000),
  });
  const campaigns = useQuery({ queryKey: keys.campaigns, queryFn: hub.campaigns });
  const channels = useQuery({ queryKey: keys.channels, queryFn: hub.channels });

  // "Nur diesen Kanal" from the command palette.
  const onlyChannel = route.name === 'library' ? route.channelId : undefined;
  useEffect(() => {
    if (!onlyChannel || !channels.data) return;
    setHiddenChannels(new Set(channels.data.filter((c) => c.id !== onlyChannel).map((c) => c.id)));
  }, [onlyChannel, channels.data]);

  const over = useFileDrop((paths) => {
    const video = paths.find((p) => VIDEO_EXTENSIONS.includes(fileExt(p)));
    if (!video) {
      toast({ tone: 'error', title: 'Kein Video erkannt', description: `Erlaubt sind ${VIDEO_FORMATS_LABEL}.` });
      return;
    }
    void newPost(video);
  }, canCreate);

  const visible = useMemo(() => {
    const filter = STATUS_FILTERS.find((f) => f.value === status)!;
    const list = (posts.data ?? []).filter((p) => {
      if (filter.match.length > 0 && !filter.match.includes(p.status)) return false;
      if (hiddenChannels.size > 0 && p.targets.length > 0 && p.targets.every((t) => hiddenChannels.has(t.channel.id))) return false;
      return true;
    });
    return sortPosts(list, sort);
  }, [posts.data, status, hiddenChannels, sort]);

  const upcoming = useMemo(
    () =>
      (posts.data ?? [])
        .filter((p) => (p.status === 'scheduled' || p.status === 'approved' || p.status === 'in_review') && effectiveTime(p))
        .filter((p) => new Date(effectiveTime(p)!).getTime() > Date.now() - 3_600_000)
        .sort((a, b) => new Date(effectiveTime(a)!).getTime() - new Date(effectiveTime(b)!).getTime())
        .slice(0, 8),
    [posts.data],
  );

  const toggleChannel = (id: string, show: boolean) =>
    setHiddenChannels((set) => {
      const next = new Set(set);
      if (show) next.delete(id);
      else next.add(id);
      return next;
    });

  const total = posts.data?.length;
  const filtered = status !== 'all' || hiddenChannels.size > 0;

  return (
    <>
      <Sidebar label="Kampagnen und Filter" collapseKey="library">
        <PanelHeader title="Kampagnen" />
        <div className="flex flex-col gap-3.5 px-2.5 pb-2">
          <SearchField value={query} onChange={setQuery} placeholder="Posts suchen…" label="Posts suchen" />
          <div className="flex flex-wrap gap-[5px]" role="group" aria-label="Status filtern">
            {STATUS_FILTERS.map((f) => (
              <ToggleChip key={f.value} pressed={status === f.value} onClick={() => setStatus(f.value)}>
                {f.label}
              </ToggleChip>
            ))}
          </div>
        </div>
        <nav aria-label="Kampagnen" className="flex flex-col gap-px px-1.5 py-1">
          <NavRow active={campaign === null} onClick={() => setCampaign(null)} count={campaign === null && !q ? total : undefined}>
            <LayoutGrid aria-hidden="true" />
            Alle Posts
          </NavRow>
          {campaigns.data?.map((c) => (
            <NavRow key={c.name} active={campaign === c.name} onClick={() => setCampaign(c.name)} count={c.count}>
              <Folder aria-hidden="true" />
              <span className="truncate">{c.name}</span>
            </NavRow>
          ))}
          {campaigns.isError && <p className="px-2.5 py-1 text-xs text-danger">Kampagnen konnten nicht geladen werden.</p>}
        </nav>
        {(channels.data?.length ?? 0) > 0 && (
          <>
            <SectionLabel>Kanäle</SectionLabel>
            <div className="flex flex-col gap-2 px-3 pb-4">
              {channels.data!.map((ch) => (
                <label key={ch.id} className="flex min-w-0 cursor-pointer items-center gap-2 text-xs">
                  <Checkbox checked={!hiddenChannels.has(ch.id)} onCheckedChange={(v) => toggleChannel(ch.id, v)} />
                  <ChannelLabel channel={ch} />
                </label>
              ))}
            </div>
          </>
        )}
      </Sidebar>

      <Main label="Posts" className="relative">
        <div className="mb-4 flex items-center justify-between gap-3">
          <div className="flex min-w-0 items-center gap-2.5">
            <h1 className="truncate text-xl font-semibold">{campaign ?? (q ? 'Suchergebnis' : 'Alle Posts')}</h1>
            {total !== undefined && (
              <span className="text-muted" title={filtered ? 'Gefiltert nach Status oder Kanal' : undefined}>
                {filtered ? `${visible.length} von ${total}` : total}
              </span>
            )}
          </div>
          <Select aria-label="Sortierung" value={sort} onChange={setSort} options={SORTS} className="w-[180px]" />
        </div>

        {posts.isPending ? (
          <LoadingState label="Posts werden geladen…" />
        ) : posts.isError && !posts.data ? (
          <ErrorState error={posts.error} onRetry={() => void posts.refetch()} title="Posts konnten nicht geladen werden" />
        ) : (
          <Refreshing active={posts.isPlaceholderData} className="grid grid-cols-[repeat(auto-fill,minmax(210px,1fr))] gap-3.5">
            {visible.map((post) => (
              <PostCard key={post.id} post={post} channels={channels.data ?? []} onOpen={() => void navigate({ name: 'composer', postId: post.id })} />
            ))}
            {canCreate && (
              <button
                type="button"
                onClick={() => void newPost()}
                className={cn(
                  'flex min-h-[228px] cursor-pointer flex-col items-center justify-center gap-2.5 rounded-md border border-dashed border-line-strong bg-transparent p-5 text-center hover:border-primary',
                  over && 'border-primary bg-accent-soft',
                )}
              >
                <Upload aria-hidden="true" className="size-5 text-muted" />
                <span className="font-semibold">Video hierher ziehen</span>
                <span className="text-xs text-muted">{VIDEO_FORMATS_LABEL} · legt direkt einen Entwurf an</span>
              </button>
            )}
          </Refreshing>
        )}
        {!posts.isPending && posts.data && visible.length === 0 && !canCreate && (
          <EmptyState icon={<Inbox />} title="Keine Posts" description="Für diesen Filter gibt es keine Posts." />
        )}
        {over && canCreate && (
          <div className="pointer-events-none absolute inset-3 grid place-items-center rounded-lg border-2 border-dashed border-primary bg-accent-soft">
            <span className="rounded-md bg-surface px-4 py-2 font-semibold shadow-overlay">Loslassen, um einen Entwurf anzulegen</span>
          </div>
        )}
      </Main>

      <Dock label="Uploads und nächste Termine">
        <Tabs
          label="Dock"
          value={dockTab}
          onChange={setDockTab}
          listClassName="border-b border-line px-3 pt-3 pb-2"
          tabs={[
            { value: 'uploads', label: 'Uploads' },
            { value: 'next', label: 'Als Nächstes' },
          ]}
        >
          <TabPanel value="uploads">
            <UploadList kinds={['media']} />
          </TabPanel>
          <TabPanel value="next">
            {upcoming.length === 0 ? (
              <p className="px-3.5 py-6 text-center text-xs text-muted">Nichts geplant.</p>
            ) : (
              <ul className="m-0 flex list-none flex-col gap-0.5 p-2">
                {upcoming.map((p) => {
                  const t = effectiveTime(p)!;
                  return (
                    <li key={p.id}>
                      <button
                        type="button"
                        onClick={() => void navigate({ name: 'composer', postId: p.id })}
                        className="flex w-full cursor-pointer items-start gap-2 rounded-sm p-2 text-left hover:bg-surface-raised"
                      >
                        <span className={cn('w-[54px] shrink-0 font-mono text-xs', p.status === 'scheduled' ? 'text-primary' : 'text-muted')}>{formatTime(t)}</span>
                        <span className="flex min-w-0 flex-col gap-0.5">
                          <span className="truncate text-sm">{p.title || 'Ohne Titel'}</span>
                          <span className="flex items-center gap-1">
                            {[...new Set(p.targets.map((tg) => tg.channel.platform))].map((pl) => (
                              <PlatformIcon key={pl} platform={pl} label className="size-3" />
                            ))}
                            <span className="text-micro text-muted" title={formatAbsolute(t)}>
                              {relativeDay(t)}
                              {p.status !== 'scheduled' && ` · ${p.status === 'in_review' ? 'wartet auf Freigabe' : 'noch nicht geplant'}`}
                            </span>
                          </span>
                        </span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
          </TabPanel>
        </Tabs>
      </Dock>
    </>
  );
}

function PostCard({ post, channels, onOpen }: { post: Post; channels: Channel[]; onOpen: () => void }) {
  const targeted = new Set(post.targets.map((t) => t.channel.platform));
  const missing = PLATFORMS.filter((p) => !targeted.has(p) && channels.some((c) => c.platform === p));
  return (
    <button
      type="button"
      onClick={onOpen}
      className={cn(
        'flex cursor-pointer flex-col overflow-hidden rounded-md border border-line bg-surface p-0 text-left text-text hover:border-line-strong',
        post.status === 'scheduled' && 'border-primary hover:border-primary',
      )}
      aria-label={`${post.title || 'Ohne Titel'} öffnen`}
    >
      <PostThumb post={post} className="h-[124px] w-full rounded-none" />
      <div className="flex flex-col gap-2 px-3 pt-2.5 pb-3">
        <div className="flex items-center justify-between gap-2">
          <span className="truncate font-semibold">{post.title || 'Ohne Titel'}</span>
          <span className="flex shrink-0 items-center gap-1.5">
            {!!post.comment_count && (
              <span
                className={cn('flex items-center gap-0.5 font-mono text-micro', post.open_comment_count ? 'font-semibold text-primary' : 'text-muted')}
                title={post.open_comment_count ? `${post.open_comment_count} offene von ${post.comment_count} Kommentaren` : `${post.comment_count} Kommentare, alle erledigt`}
                aria-label={post.open_comment_count ? `${post.open_comment_count} offene Kommentare` : `${post.comment_count} Kommentare`}
              >
                <MessageSquare aria-hidden="true" className="size-3" />
                {post.open_comment_count || post.comment_count}
              </span>
            )}
            <StatusBadge status={post.status} />
          </span>
        </div>
        {post.targets.map((t) => {
          const time = targetTime(post, t);
          let text: string;
          let tone = 'text-muted';
          let exact: string | undefined;
          if (t.status === 'published') {
            text = TARGET_STATUS.published.label;
            tone = 'text-success';
          } else if (t.status === 'failed') {
            text = t.error ?? TARGET_STATUS.failed.label;
            tone = 'text-danger';
          } else if (t.status === 'manual') {
            text = TARGET_STATUS.manual.label;
            tone = 'text-warning';
          } else if (t.status === 'uploading' || t.status === 'processing') {
            text = TARGET_STATUS[t.status].label;
            tone = 'text-primary';
          } else {
            text = time ? formatWhen(time) : 'ohne Termin';
            if (time) exact = formatAbsolute(time);
          }
          return (
            <div key={t.id} className="flex min-w-0 items-center gap-[7px] text-xs">
              <ChannelLabel channel={t.channel} className="min-w-0" />
              <span className={cn('ml-auto max-w-[55%] shrink-0 truncate font-mono text-micro', tone)} title={exact ?? text}>
                {text}
              </span>
            </div>
          );
        })}
        {missing.map((p) => (
          <div key={p} className="flex items-center gap-[7px] text-xs text-muted">
            <PlatformIcon platform={p} className="opacity-40 grayscale" />
            {PLATFORM_LABEL[p]}
            <span className="ml-auto font-mono text-micro">aus</span>
          </div>
        ))}
        {post.targets.length === 0 && missing.length === 0 && <Badge tone="muted">Noch keine Kanäle</Badge>}
        {post.campaign && <span className="truncate text-micro text-muted">{post.campaign}</span>}
      </div>
    </button>
  );
}
