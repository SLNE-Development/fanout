/**
 * "Trends": rising topics, fast-growing videos and the own hashtags from the trend radar, the watchlists that
 * steer the radar, and the team's idea list ("Als Idee speichern", "Daraus Post anlegen").
 */
import { formatAbsolute, formatCompact, formatNumber, formatRelative, plural } from '@fanout/ui/format';
import { ActionMenu } from '@fanout/ui/components/action-menu';
import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { useConfirm } from '@fanout/ui/components/confirm';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Input, Textarea } from '@fanout/ui/components/input';
import { SectionLabel, Segmented } from '@fanout/ui/components/misc';
import { Select } from '@fanout/ui/components/select';
import { EmptyState, ErrorState, InlineError, LoadingState, Spinner } from '@fanout/ui/components/state';
import { Table, Td, Th } from '@fanout/ui/components/table';
import { useToast } from '@fanout/ui/components/toast';
import { useMutation, useQuery } from '@tanstack/react-query';
import { openUrl } from '@tauri-apps/plugin-opener';
import { Ellipsis, ExternalLink, FilePlus2, Lightbulb, Pencil, Plus, RefreshCw, Trash2, TrendingUp } from 'lucide-react';
import { useState } from 'react';
import { Main, Sidebar } from '../components/Shell';
import { TagInput } from '../components/TagInput';
import { NavRow, PanelHeader, SearchField } from '../components/ui';
import { YOUTUBE_CATEGORIES } from '../lib/constants';
import { formatPercent } from '../lib/format';
import { HubError } from '../lib/hub';
import { community, communityKeys, type Idea, type IdeaInput, type TrendScope, type Watchlist } from '../lib/hub/community';
import { canAnywhere } from '../lib/permissions';
import { useCreatePlannedPost } from '../lib/plannedPost';
import { queryClient } from '../lib/query';
import { useRouter } from '../lib/router';
import { useSession } from '../lib/session';
import { useDebounced } from '../lib/useDebounced';

const ALL = '__all__';
const NO_CATEGORY = '__none__';

function scopeLabel(s: Pick<TrendScope, 'kind' | 'region' | 'keyword'>, lists: Watchlist[], watchlistId?: string | null): string {
  if (s.kind === 'chart') return `Beliebt in ${s.region ?? 'DE'}`;
  const list = lists.find((l) => l.id === watchlistId);
  return `Suche „${s.keyword ?? ''}“${list ? ` · ${list.name}` : ''}`;
}

function useSaveIdea() {
  const { toast, fail } = useToast();
  return useMutation({
    mutationFn: (input: IdeaInput) => community.createIdea(input),
    onSuccess: (idea) => {
      void queryClient.invalidateQueries({ queryKey: communityKeys.allIdeas });
      toast({ tone: 'success', title: 'Als Idee gespeichert', description: idea.title });
    },
    onError: (err) => fail('Idee nicht gespeichert', err),
  });
}

function WatchlistDialog({ list, open, onOpenChange }: { list: Watchlist | null; open: boolean; onOpenChange: (o: boolean) => void }) {
  const { toast } = useToast();
  const [name, setName] = useState(list?.name ?? '');
  const [keywords, setKeywords] = useState<string[]>(list?.keywords ?? []);
  const [region, setRegion] = useState(list?.region_code ?? 'DE');
  const [category, setCategory] = useState<string>(list?.category_id ?? NO_CATEGORY);
  const save = useMutation({
    mutationFn: () => {
      const input = { name: name.trim(), keywords, region_code: region.trim().toUpperCase(), category_id: category === NO_CATEGORY ? null : category };
      return list ? community.updateWatchlist(list.id, input) : community.createWatchlist(input);
    },
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: communityKeys.watchlists });
      onOpenChange(false);
      toast({ tone: 'success', title: list ? 'Liste gespeichert' : 'Liste angelegt', description: 'Neue Suchbegriffe kommen beim nächsten täglichen Abruf dazu.' });
    },
  });
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={list ? 'Beobachtungsliste bearbeiten' : 'Neue Beobachtungsliste'}
      description="Fanout sucht einmal am Tag nach den Begriffen und zeigt, welche Themen und Videos wachsen."
      footer={
        <>
          <Button onClick={() => onOpenChange(false)}>Abbrechen</Button>
          <Button variant="primary" disabled={!name.trim() || !/^[A-Za-z]{2}$/.test(region.trim()) || save.isPending} onClick={() => save.mutate()}>
            {save.isPending && <Spinner />}
            Speichern
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label="Name" htmlFor="wl-name">
          <Input id="wl-name" value={name} maxLength={80} onChange={(e) => setName(e.target.value)} placeholder="z. B. Fitness" />
        </Field>
        <Field label="Suchbegriffe" htmlFor="wl-keywords" help="Bis zu 10 Begriffe, Enter fügt hinzu.">
          <TagInput id="wl-keywords" value={keywords} onChange={setKeywords} max={10} normalize={(s) => s.trim().slice(0, 80)} />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Land" htmlFor="wl-region" help="Zweistelliger Ländercode, z. B. DE, AT, CH">
            <Input id="wl-region" value={region} maxLength={2} onChange={(e) => setRegion(e.target.value)} />
          </Field>
          <Field label="YouTube-Kategorie" htmlFor="wl-category">
            <Select
              id="wl-category"
              value={category}
              onChange={setCategory}
              options={[{ value: NO_CATEGORY, label: 'Alle Kategorien' }, ...YOUTUBE_CATEGORIES.map((c) => ({ value: c.id, label: c.label }))]}
            />
          </Field>
        </div>
        <InlineError error={save.error} />
      </div>
    </Dialog>
  );
}

function TrendsView({ canManage, canCreateIdea }: { canManage: boolean; canCreateIdea: boolean }) {
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const [scope, setScope] = useState<string>(ALL);
  const [editing, setEditing] = useState<Watchlist | null | 'new'>(null);
  const [syncing, setSyncing] = useState(false);
  const watchlists = useQuery({ queryKey: communityKeys.watchlists, queryFn: community.watchlists });
  const query = scope === ALL ? {} : { scope };
  const trends = useQuery({ queryKey: communityKeys.trends(query), queryFn: () => community.trends(query) });
  const saveIdea = useSaveIdea();
  const lists = watchlists.data ?? [];

  const sync = async () => {
    setSyncing(true);
    try {
      await community.syncTrends();
      toast({ tone: 'success', title: 'Abruf gestartet', description: 'Neue Trends erscheinen in ein paar Minuten.' });
      setTimeout(() => void queryClient.invalidateQueries({ queryKey: communityKeys.allTrends }), 60_000);
    } catch (err) {
      if (err instanceof HubError && err.status === 409) toast({ tone: 'info', title: 'Gerade erst abgerufen', description: err.message });
      else fail('Abruf fehlgeschlagen', err);
    } finally {
      setSyncing(false);
    }
  };

  const removeList = (l: Watchlist) =>
    void confirm({
      title: 'Liste löschen?',
      description: `„${l.name}“ und ihre gesammelten Trends werden gelöscht.`,
      confirmLabel: 'Löschen',
      danger: true,
      onConfirm: async () => {
        await community.deleteWatchlist(l.id);
        void queryClient.invalidateQueries({ queryKey: communityKeys.watchlists });
        void queryClient.invalidateQueries({ queryKey: communityKeys.allTrends });
        if (scope.includes(l.id)) setScope(ALL);
      },
    });

  const data = trends.data;
  const scopes = data?.scopes ?? [];
  const scopeName = (id: string) => {
    const s = scopes.find((x) => x.scope === id);
    return s ? scopeLabel(s, lists, s.watchlist_id) : id;
  };

  return (
    <>
      <Sidebar collapseKey="trends" label="Beobachtungslisten">
        <PanelHeader
          title="Beobachtungslisten"
          actions={
            canManage && (
              <Button size="icon-sm" variant="ghost" aria-label="Neue Liste" onClick={() => setEditing('new')}>
                <Plus />
              </Button>
            )
          }
        />
        <div className="flex flex-col gap-0.5 px-2">
          {lists.map((l) => (
            <div key={l.id} className="group relative">
              <NavRow active={scopes.some((s) => s.scope === scope && s.watchlist_id === l.id)} count={l.keywords.length} title={l.keywords.join(', ')}>
                {l.name}
              </NavRow>
              {canManage && (
                <ActionMenu
                  label={`Aktionen für ${l.name}`}
                  trigger={<Ellipsis />}
                  triggerClassName="absolute top-1/2 right-7 size-6 -translate-y-1/2 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 data-[popup-open]:opacity-100"
                  items={[
                    { label: 'Bearbeiten', icon: <Pencil />, onSelect: () => setEditing(l) },
                    { label: 'Löschen', icon: <Trash2 />, danger: true, onSelect: () => removeList(l) },
                  ]}
                />
              )}
            </div>
          ))}
          {watchlists.data && lists.length === 0 && <p className="px-2 text-xs text-muted">Noch keine Listen. Ohne Liste zeigt der Radar die beliebten Videos in Deutschland.</p>}
        </div>
        <SectionLabel className="mt-2">Hinweis</SectionLabel>
        <p className="px-3 pb-4 text-xs text-muted">
          Der Radar fragt alle sechs Stunden bei YouTube nach. Ein Thema gilt als „steigend“, wenn es deutlich schneller wächst als in der Woche davor.
        </p>
      </Sidebar>
      <Main label="Trends" className="flex flex-col gap-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h1 className="text-xl font-semibold">Trend-Radar</h1>
          <div className="flex items-center gap-2">
            <Select
              aria-label="Bereich"
              className="w-[260px]"
              value={scope}
              onChange={setScope}
              options={[{ value: ALL, label: 'Alle Bereiche' }, ...scopes.map((s) => ({ value: s.scope, label: scopeLabel(s, lists, s.watchlist_id) }))]}
            />
            {canManage && (
              <Button onClick={() => void sync()} disabled={syncing}>
                {syncing ? <Spinner /> : <RefreshCw />}
                Jetzt aktualisieren
              </Button>
            )}
          </div>
        </div>
        {trends.isPending ? (
          <LoadingState label="Trends werden geladen…" />
        ) : trends.isError && !data ? (
          <ErrorState error={trends.error} onRetry={() => void trends.refetch()} />
        ) : !data || (data.rising.length === 0 && data.top_videos.length === 0) ? (
          <EmptyState icon={<TrendingUp />} title="Noch keine Trends" description="Sobald der Radar das erste Mal gelaufen ist, erscheinen hier Themen und Videos." />
        ) : (
          <>
            <Card>
              <CardHeader title="Steigende Themen" meta={plural(data.rising.length, 'Thema', 'Themen')} />
              <CardBody className="flex flex-wrap gap-2">
                {data.rising.map((r) => (
                  <span key={`${r.scope}-${r.term}`} className="flex items-center gap-1.5 rounded-full border border-line bg-surface-raised py-0.5 pr-1 pl-2.5 text-sm" title={`${scopeName(r.scope)} · ${plural(r.videos, 'Video', 'Videos')}`}>
                    <b className="font-semibold">{r.term}</b>
                    {r.is_new ? <Badge tone="accent">neu</Badge> : r.growth !== null && <Badge tone="success">+{formatPercent(r.growth)}</Badge>}
                    {canCreateIdea && (
                      <Button
                        size="icon-sm"
                        variant="ghost"
                        aria-label={`„${r.term}“ als Idee speichern`}
                        title="Als Idee speichern"
                        onClick={() => saveIdea.mutate({ title: r.term, note: `Steigendes Thema (${scopeName(r.scope)})`, source_link: data.top_videos.find((v) => v.tags.includes(r.term))?.url ?? null })}
                      >
                        <Lightbulb />
                      </Button>
                    )}
                  </span>
                ))}
                {data.rising.length === 0 && <span className="text-xs text-muted">Gerade steigt nichts auffällig.</span>}
              </CardBody>
            </Card>
            <Card>
              <CardHeader title="Schnell wachsende Videos" meta="Aufrufe pro Stunde seit Veröffentlichung" />
              <div className="overflow-x-auto border-t border-line">
                <Table>
                  <thead>
                    <tr>
                      <Th>Video</Th>
                      <Th className="text-right">Aufrufe/h</Th>
                      <Th className="text-right">Aufrufe</Th>
                      <Th>Bereich</Th>
                      <Th />
                    </tr>
                  </thead>
                  <tbody>
                    {data.top_videos.slice(0, 30).map((v) => (
                      <tr key={`${v.scope}-${v.video_id}`}>
                        <Td>
                          <div className="flex min-w-0 flex-col">
                            <span className="max-w-[420px] truncate font-semibold" title={v.title}>
                              {v.title}
                            </span>
                            <span className="text-xs text-muted">
                              {v.channel_title}
                              {v.published_at && <span title={formatAbsolute(v.published_at)}> · {formatRelative(v.published_at)}</span>}
                            </span>
                          </div>
                        </Td>
                        <Td className="text-right font-mono">{formatCompact(v.views_per_hour)}</Td>
                        <Td className="text-right font-mono" title={formatNumber(v.views)}>
                          {formatCompact(v.views)}
                        </Td>
                        <Td className="text-xs text-muted">{scopeName(v.scope)}</Td>
                        <Td>
                          <span className="flex justify-end gap-1">
                            {canCreateIdea && (
                              <Button size="sm" variant="ghost" onClick={() => saveIdea.mutate({ title: v.title.slice(0, 200), note: `Trend-Video von ${v.channel_title}`, source_link: v.url })}>
                                <Lightbulb />
                                Als Idee speichern
                              </Button>
                            )}
                            <Button size="icon-sm" variant="ghost" aria-label="Auf YouTube öffnen" onClick={() => void openUrl(v.url)}>
                              <ExternalLink />
                            </Button>
                          </span>
                        </Td>
                      </tr>
                    ))}
                  </tbody>
                </Table>
              </div>
            </Card>
            {data.own_hashtags.length > 0 && (
              <Card>
                <CardHeader title="Eigene Hashtags" meta="Aufrufe eurer Posts mit dem Hashtag, letzte 7 Tage gegenüber den 7 davor" />
                <div className="overflow-x-auto border-t border-line">
                  <Table>
                    <thead>
                      <tr>
                        <Th>Hashtag</Th>
                        <Th className="text-right">Posts</Th>
                        <Th className="text-right">Aufrufe (7 Tage)</Th>
                        <Th className="text-right">Veränderung</Th>
                      </tr>
                    </thead>
                    <tbody>
                      {data.own_hashtags.slice(0, 20).map((h) => (
                        <tr key={h.tag}>
                          <Td className="font-semibold">#{h.tag.replace(/^#/, '')}</Td>
                          <Td className="text-right font-mono">{h.posts}</Td>
                          <Td className="text-right font-mono">{formatCompact(h.views_last_7d)}</Td>
                          <Td className={h.growth === null ? 'text-right text-muted' : h.growth >= 0 ? 'text-right text-success' : 'text-right text-danger'}>
                            {h.growth === null ? '–' : `${h.growth >= 0 ? '+' : ''}${formatPercent(h.growth)}`}
                          </Td>
                        </tr>
                      ))}
                    </tbody>
                  </Table>
                </div>
              </Card>
            )}
          </>
        )}
      </Main>
      {editing !== null && <WatchlistDialog key={editing === 'new' ? 'new' : editing.id} list={editing === 'new' ? null : editing} open onOpenChange={(o) => !o && setEditing(null)} />}
    </>
  );
}

function IdeaDialog({ idea, onClose }: { idea: Idea | null; onClose: () => void }) {
  const { toast } = useToast();
  const [title, setTitle] = useState(idea?.title ?? '');
  const [note, setNote] = useState(idea?.note ?? '');
  const [link, setLink] = useState(idea?.source_link ?? '');
  const validLink = !link.trim() || /^https?:\/\/\S+$/.test(link.trim());
  const save = useMutation({
    mutationFn: () => {
      const input = { title: title.trim(), note, source_link: link.trim() || null };
      return idea ? community.updateIdea(idea.id, input) : community.createIdea(input);
    },
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: communityKeys.allIdeas });
      toast({ tone: 'success', title: idea ? 'Idee gespeichert' : 'Idee angelegt' });
      onClose();
    },
  });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={idea ? 'Idee bearbeiten' : 'Neue Idee'}
      footer={
        <>
          <Button onClick={onClose}>Abbrechen</Button>
          <Button variant="primary" disabled={!title.trim() || !validLink || save.isPending} onClick={() => save.mutate()}>
            {save.isPending && <Spinner />}
            Speichern
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label="Titel" htmlFor="idea-title">
          <Input id="idea-title" value={title} maxLength={200} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <Field label="Notiz" htmlFor="idea-note">
          <Textarea id="idea-note" rows={4} value={note} onChange={(e) => setNote(e.target.value)} />
        </Field>
        <Field label="Link (optional)" htmlFor="idea-link" error={validLink ? undefined : 'Bitte einen Link mit http:// oder https:// eintragen.'}>
          <Input id="idea-link" value={link} onChange={(e) => setLink(e.target.value)} placeholder="https://…" />
        </Field>
        <InlineError error={save.error} />
      </div>
    </Dialog>
  );
}

function IdeasView() {
  const { me } = useSession();
  const confirm = useConfirm();
  const planned = useCreatePlannedPost();
  const [search, setSearch] = useState('');
  const q = useDebounced(search.trim(), 300);
  const [editing, setEditing] = useState<Idea | null | 'new'>(null);
  const [creating, setCreating] = useState<string | null>(null);
  const ideas = useQuery({ queryKey: communityKeys.ideas(q), queryFn: () => community.ideas(q || undefined) });
  const canCreate = canAnywhere(me, 'post.create');
  const canEdit = (i: Idea) => i.created_by?.id === me.id || canAnywhere(me, 'post.edit.any');

  const makePost = async (i: Idea) => {
    setCreating(i.id);
    await planned.fromIdea(i);
    setCreating(null);
  };

  return (
    <Main label="Ideen" className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="text-xl font-semibold">Ideen</h1>
        <div className="flex items-center gap-2">
          <SearchField value={search} onChange={setSearch} placeholder="Ideen durchsuchen…" label="Ideen durchsuchen" className="w-[260px]" />
          {canCreate && (
            <Button variant="primary" onClick={() => setEditing('new')}>
              <Plus />
              Neue Idee
            </Button>
          )}
        </div>
      </div>
      {ideas.isPending ? (
        <LoadingState />
      ) : ideas.isError && !ideas.data ? (
        <ErrorState error={ideas.error} onRetry={() => void ideas.refetch()} />
      ) : ideas.data.length === 0 ? (
        <EmptyState icon={<Lightbulb />} title={q ? 'Keine Treffer' : 'Noch keine Ideen'} description="Ideen sammeln – von Hand oder direkt aus dem Trend-Radar." />
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(280px,1fr))] gap-3">
          {ideas.data.map((i) => (
            <Card key={i.id} className="flex flex-col">
              <CardHeader
                title={<span className="line-clamp-2">{i.title}</span>}
                actions={
                  canEdit(i) && (
                    <ActionMenu
                      label={`Aktionen für ${i.title}`}
                      trigger={<Ellipsis />}
                      items={[
                        { label: 'Bearbeiten', icon: <Pencil />, onSelect: () => setEditing(i) },
                        {
                          label: 'Löschen',
                          icon: <Trash2 />,
                          danger: true,
                          onSelect: () =>
                            void confirm({
                              title: 'Idee löschen?',
                              description: `„${i.title}“ wird gelöscht.`,
                              confirmLabel: 'Löschen',
                              danger: true,
                              onConfirm: async () => {
                                await community.deleteIdea(i.id);
                                void queryClient.invalidateQueries({ queryKey: communityKeys.allIdeas });
                              },
                            }),
                        },
                      ]}
                    />
                  )
                }
              />
              <CardBody className="flex flex-1 flex-col gap-2">
                {i.note && <p className="line-clamp-4 text-sm whitespace-pre-wrap">{i.note}</p>}
                {i.source_link && (
                  <Button variant="link" className="h-auto justify-start p-0" onClick={() => void openUrl(i.source_link!)}>
                    <ExternalLink />
                    <span className="truncate">{i.source_link.replace(/^https?:\/\//, '')}</span>
                  </Button>
                )}
                <span className="mt-auto text-micro text-muted">
                  {i.created_by ? `${i.created_by.name} · ` : ''}
                  <span title={formatAbsolute(i.created_at)}>{formatRelative(i.created_at)}</span>
                </span>
                {canCreate && (
                  <Button className="self-start" onClick={() => void makePost(i)} disabled={creating !== null}>
                    {creating === i.id ? <Spinner /> : <FilePlus2 />}
                    Daraus Post anlegen
                  </Button>
                )}
              </CardBody>
            </Card>
          ))}
        </div>
      )}
      {editing !== null && <IdeaDialog key={editing === 'new' ? 'new' : editing.id} idea={editing === 'new' ? null : editing} onClose={() => setEditing(null)} />}
    </Main>
  );
}

export function Trends() {
  const { me } = useSession();
  const { route, navigate } = useRouter();
  const canTrends = canAnywhere(me, 'trend.view');
  const tab = route.name === 'trends' ? (route.tab ?? (canTrends ? 'trends' : 'ideas')) : 'trends';
  const switcher = (
    <Segmented
      name="trends-tab"
      label="Ansicht"
      value={tab}
      onChange={(t) => void navigate({ name: 'trends', tab: t })}
      options={[
        ...(canTrends ? [{ value: 'trends' as const, label: 'Trend-Radar' }] : []),
        { value: 'ideas' as const, label: 'Ideen' },
      ]}
    />
  );
  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className="flex items-center gap-3 border-b border-line bg-surface px-4 py-1.5">{switcher}</div>
      <div className="flex min-h-0 min-w-0 flex-1">
        {tab === 'trends' && canTrends ? <TrendsView canManage={canAnywhere(me, 'trend.manage')} canCreateIdea={canAnywhere(me, 'post.create')} /> : <IdeasView />}
      </div>
    </div>
  );
}
