import { Badge } from '@fanout/ui/components/badge';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { NativeSelect } from '@fanout/ui/components/input';
import { EmptyState, PLATFORM_LABEL, PlatformDot } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { Folder, Inbox, LayoutGrid, Search, Upload } from 'lucide-react';
import { useMemo, useState } from 'react';
import { PostThumb } from '../components/PostThumb';
import { Dock, Main, SideLabel, Sidebar } from '../components/Shell';
import { UploadList } from '../components/UploadList';
import { Chip, ErrorState, LoadingState, NavRow, PanelHeader, StatusBadge, Tabs } from '../components/ui';
import { TARGET_STATUS, VIDEO_EXTENSIONS } from '../lib/constants';
import { useFileDrop } from '../lib/fileDrop';
import { formatWhen } from '../lib/format';
import { hub, PLATFORMS, type Channel, type Post, type PostStatus } from '../lib/hub';
import { fileExt } from '../lib/media';
import { useNewPost } from '../lib/newPost';
import { canAnywhere } from '../lib/permissions';
import { effectiveTime, isActive, targetTime } from '../lib/posts';
import { keys } from '../lib/query';
import { useRouter } from '../lib/router';
import { useSession } from '../lib/session';
import { useToast } from '../lib/toast';

type StatusFilter = 'all' | 'draft' | 'review' | 'approved' | 'scheduled' | 'live' | 'error';
const STATUS_FILTERS: { value: StatusFilter; label: string; match: PostStatus[] }[] = [
  { value: 'all', label: 'Alle', match: [] },
  { value: 'draft', label: 'Entwürfe', match: ['draft'] },
  { value: 'review', label: 'Zur Freigabe', match: ['in_review'] },
  { value: 'approved', label: 'Freigegeben', match: ['approved'] },
  { value: 'scheduled', label: 'Geplant', match: ['scheduled', 'publishing'] },
  { value: 'live', label: 'Live', match: ['published'] },
  { value: 'error', label: 'Fehler', match: ['failed', 'partially_failed'] },
];

type Sort = 'updated' | 'created' | 'schedule' | 'title';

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
  const { navigate } = useRouter();
  const newPost = useNewPost();
  const { toast } = useToast();
  const [q, setQ] = useState('');
  const [status, setStatus] = useState<StatusFilter>('all');
  const [campaign, setCampaign] = useState<string | null>(null);
  const [hiddenChannels, setHiddenChannels] = useState<Set<string>>(new Set());
  const [sort, setSort] = useState<Sort>('updated');
  const [dockTab, setDockTab] = useState<'uploads' | 'next'>('uploads');
  const canCreate = canAnywhere(me, 'post.create');

  const posts = useQuery({
    queryKey: keys.posts({ campaign, q }),
    queryFn: () => hub.posts({ campaign: campaign ?? undefined, q: q.trim() || undefined }),
    refetchInterval: (query) => (query.state.data?.some(isActive) ? 10_000 : 60_000),
  });
  const campaigns = useQuery({ queryKey: keys.campaigns, queryFn: hub.campaigns });
  const channels = useQuery({ queryKey: keys.channels, queryFn: hub.channels });

  const over = useFileDrop((paths) => {
    const video = paths.find((p) => VIDEO_EXTENSIONS.includes(fileExt(p)));
    if (!video) {
      toast({ tone: 'error', title: 'Kein Video erkannt', description: 'Erlaubt sind MP4, MOV, M4V und WebM.' });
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

  return (
    <>
      <Sidebar label="Kampagnen und Filter" collapseKey="library">
        <PanelHeader title="Kampagnen" />
        <div className="flex flex-col gap-3.5 px-2.5 pb-2">
          <label className="flex h-7 items-center gap-2 rounded-sm border border-line bg-surface-sunken px-2 text-muted focus-within:outline-2 focus-within:outline-primary">
            <Search aria-hidden="true" className="size-3.5" />
            <input
              type="search"
              value={q}
              onChange={(e) => setQ(e.target.value)}
              placeholder="Posts suchen…"
              aria-label="Posts suchen"
              className="min-w-0 flex-1 border-0 bg-transparent text-[12.5px] text-text outline-none placeholder:text-muted"
            />
          </label>
          <div className="flex flex-wrap gap-[5px]" role="group" aria-label="Status filtern">
            {STATUS_FILTERS.map((f) => (
              <Chip key={f.value} active={status === f.value} onClick={() => setStatus(f.value)}>
                {f.label}
              </Chip>
            ))}
          </div>
        </div>
        <nav aria-label="Kampagnen" className="flex flex-col gap-px px-1.5 py-1">
          <NavRow active={campaign === null} onClick={() => setCampaign(null)} count={campaign === null ? posts.data?.length : undefined}>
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
            <SideLabel>Kanäle</SideLabel>
            <div className="flex flex-col gap-2 px-3 pb-4">
              {channels.data!.map((ch) => (
                <label key={ch.id} className="flex cursor-pointer items-center gap-2 text-xs">
                  <Checkbox checked={!hiddenChannels.has(ch.id)} onCheckedChange={(v) => toggleChannel(ch.id, v)} />
                  <PlatformDot platform={ch.platform} label={ch.display_name} />
                </label>
              ))}
            </div>
          </>
        )}
      </Sidebar>

      <Main label="Posts" className="relative">
        <div className="mb-4 flex items-center justify-between gap-3">
          <div className="flex min-w-0 items-center gap-2.5">
            <h1 className="truncate text-xl font-semibold">{campaign ?? 'Alle Posts'}</h1>
            <span className="text-muted">{visible.length}</span>
          </div>
          <NativeSelect aria-label="Sortierung" value={sort} onChange={(e) => setSort(e.target.value as Sort)} className="w-[180px]">
            <option value="updated">Zuletzt bearbeitet</option>
            <option value="created">Neueste zuerst</option>
            <option value="schedule">Nach Termin</option>
            <option value="title">Titel A–Z</option>
          </NativeSelect>
        </div>

        {posts.isPending ? (
          <LoadingState label="Posts werden geladen…" />
        ) : posts.isError ? (
          <ErrorState error={posts.error} onRetry={() => void posts.refetch()} title="Posts konnten nicht geladen werden" />
        ) : (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(210px,1fr))] gap-3.5">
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
                <span className="text-xs text-muted">MP4 oder MOV · legt direkt einen Entwurf an</span>
              </button>
            )}
          </div>
        )}
        {!posts.isPending && !posts.isError && visible.length === 0 && !canCreate && (
          <EmptyState icon={<Inbox />} title="Keine Posts" description="Für diesen Filter gibt es keine Posts." />
        )}
        {over && canCreate && (
          <div className="pointer-events-none absolute inset-3 grid place-items-center rounded-lg border-2 border-dashed border-primary bg-accent-soft">
            <span className="rounded-md bg-surface px-4 py-2 font-semibold shadow-overlay">Loslassen, um einen Entwurf anzulegen</span>
          </div>
        )}
      </Main>

      <Dock label="Uploads und nächste Termine" width={300}>
        <div className="flex items-center border-b border-line px-3 pt-3 pb-2">
          <Tabs
            label="Dock"
            value={dockTab}
            onChange={setDockTab}
            tabs={[
              { value: 'uploads', label: 'Uploads' },
              { value: 'next', label: 'Als Nächstes' },
            ]}
          />
        </div>
        {dockTab === 'uploads' ? (
          <UploadList kinds={['media']} />
        ) : upcoming.length === 0 ? (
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
                    <span className={cn('w-[54px] shrink-0 font-mono text-xs', p.status === 'scheduled' ? 'text-primary' : 'text-muted')}>
                      {new Date(t).toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' })}
                    </span>
                    <span className="flex min-w-0 flex-col gap-0.5">
                      <span className="truncate text-[13px]">{p.title || 'Ohne Titel'}</span>
                      <span className="flex items-center gap-1">
                        {p.targets.map((tg) => (
                          <PlatformDot key={tg.id} platform={tg.channel.platform} label={false} />
                        ))}
                        <span className="text-[11px] text-muted">
                          {formatWhen(t).replace(/ \d\d:\d\d$/, '')}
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
          <StatusBadge status={post.status} />
        </div>
        {post.targets.map((t) => {
          const time = targetTime(post, t);
          let text: string;
          let tone = 'text-muted';
          if (t.status === 'published') {
            text = 'live';
            tone = 'text-success';
          } else if (t.status === 'failed') {
            text = t.error ?? 'fehlgeschlagen';
            tone = 'text-danger';
          } else if (t.status === 'uploading' || t.status === 'processing') {
            text = TARGET_STATUS[t.status].label;
            tone = 'text-primary';
          } else {
            text = time ? formatWhen(time) : 'ohne Termin';
          }
          return (
            <div key={t.id} className="flex min-w-0 items-center gap-[7px] text-xs">
              <PlatformDot platform={t.channel.platform} label={t.channel.display_name} className="min-w-0 truncate" />
              <span className={cn('ml-auto max-w-[55%] shrink-0 truncate font-mono text-[11px]', tone)} title={text}>
                {text}
              </span>
            </div>
          );
        })}
        {missing.map((p) => (
          <div key={p} className="flex items-center gap-[7px] text-xs text-muted">
            <span aria-hidden="true" className="size-2 rounded-full bg-line" />
            {PLATFORM_LABEL[p]}
            <span className="ml-auto font-mono text-[11px]">aus</span>
          </div>
        ))}
        {post.targets.length === 0 && missing.length === 0 && <Badge tone="muted">Noch keine Kanäle</Badge>}
        {post.campaign && <span className="truncate text-[11px] text-muted">{post.campaign}</span>}
      </div>
    </button>
  );
}
