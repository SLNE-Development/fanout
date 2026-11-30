/**
 * "Kommentare": one inbox for the comments on YouTube and Instagram (TikTok offers no way to read them). Filter,
 * answer inline, hide or delete where the platform allows it, mark as done, and label the mood with the local AI.
 */
import { formatAbsolute, formatNumber, formatRelative, plural } from '@fanout/ui/format';
import { Badge, type BadgeTone } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Chip } from '@fanout/ui/components/chip';
import { useConfirm } from '@fanout/ui/components/confirm';
import { Textarea } from '@fanout/ui/components/input';
import { SectionLabel, Segmented } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { Select } from '@fanout/ui/components/select';
import { EmptyState, ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { useInfiniteQuery, useMutation, useQuery } from '@tanstack/react-query';
import { openUrl } from '@tauri-apps/plugin-opener';
import { Check, Ellipsis, Eye, EyeOff, ExternalLink, Heart, MessagesSquare, RefreshCw, Reply, Send, Sparkles, Trash2, Undo2, X } from 'lucide-react';
import { useMemo, useState } from 'react';
import { ActionMenu, type MenuAction } from '@fanout/ui/components/action-menu';
import { Main, Sidebar } from '../components/Shell';
import { ChannelLabel, SearchField, SwitchField } from '../components/ui';
import { localAi, LOCAL_AI_MISSING, type Sentiment as LocalSentiment } from '../lib/engine';
import { hub, HubError } from '../lib/hub';
import { community, communityKeys, INBOX_REPLY_MAX, SENTIMENT_LABEL, type InboxComment, type InboxQuery, type Sentiment } from '../lib/hub/community';
import { canAnywhere, canOnChannel } from '../lib/permissions';
import { keys, queryClient } from '../lib/query';
import { useRouter } from '../lib/router';
import { useSession } from '../lib/session';
import { useDebounced } from '../lib/useDebounced';

const PAGE = 100;
const ALL = '__all__';
const SENTIMENT_TONE: Record<Sentiment, BadgeTone> = { positive: 'success', neutral: 'muted', negative: 'danger', question: 'accent' };

/** The local model also knows "spam"; the Hub stores four moods, so spam counts as negative. */
function toHubSentiment(s: LocalSentiment): Sentiment {
  return s === 'spam' ? 'negative' : s;
}

function patchCached(updated: InboxComment) {
  queryClient.setQueriesData<{ pages: InboxComment[][]; pageParams: unknown[] }>({ queryKey: communityKeys.allInbox }, (data) =>
    data ? { ...data, pages: data.pages.map((p) => p.map((c) => (c.id === updated.id ? updated : c))) } : data,
  );
}

function CommentRow({ comment, canModerate }: { comment: InboxComment; canModerate: boolean }) {
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const { navigate } = useRouter();
  const [replying, setReplying] = useState(false);
  const [text, setText] = useState('');
  const instagram = comment.channel.platform === 'instagram';

  const after = (c: InboxComment) => {
    patchCached(c);
    void queryClient.invalidateQueries({ queryKey: communityKeys.allInbox });
  };
  const reply = useMutation({
    mutationFn: () => community.reply(comment.id, text.trim()),
    onSuccess: (c) => {
      after(c);
      setReplying(false);
      setText('');
      toast({ tone: 'success', title: 'Antwort gesendet', description: `als ${comment.channel.display_name}` });
    },
    onError: (err) => fail('Antwort nicht gesendet', err),
  });
  const hide = useMutation({ mutationFn: (h: boolean) => community.hide(comment.id, h), onSuccess: after, onError: (err) => fail('Ausblenden fehlgeschlagen', err) });
  const done = useMutation({ mutationFn: (d: boolean) => community.markDone(comment.id, d), onSuccess: after, onError: (err) => fail('Status nicht geändert', err) });

  const remove = () =>
    void confirm({
      title: 'Kommentar löschen?',
      description: `Der Kommentar von ${comment.author_name} wird auf Instagram gelöscht. Das lässt sich nicht rückgängig machen.`,
      confirmLabel: 'Löschen',
      danger: true,
      onConfirm: async () => {
        await community.remove(comment.id);
        void queryClient.invalidateQueries({ queryKey: communityKeys.allInbox });
      },
    });

  const menu: MenuAction[] = [
    ...(comment.url ? [{ label: instagram ? 'Post auf Instagram öffnen' : 'Auf YouTube öffnen', icon: <ExternalLink />, onSelect: () => void openUrl(comment.url!) }] : []),
    ...(comment.post_id ? [{ label: 'Post in Fanout öffnen', icon: <ExternalLink />, onSelect: () => void navigate({ name: 'composer', postId: comment.post_id! }) }] : []),
    ...(canModerate
      ? [
          { label: comment.hidden ? 'Wieder einblenden' : 'Ausblenden', icon: comment.hidden ? <Eye /> : <EyeOff />, onSelect: () => hide.mutate(!comment.hidden), separated: true },
          ...(instagram
            ? [{ label: 'Löschen', icon: <Trash2 />, danger: true, onSelect: remove }]
            : [{ label: 'Löschen (bei YouTube nicht möglich)', icon: <Trash2 />, disabled: true, onSelect: () => undefined }]),
        ]
      : []),
  ];

  return (
    <li className={cn('flex flex-col gap-2 border-t border-line px-3.5 py-3', comment.done_at && 'opacity-70')}>
      <div className="flex min-w-0 items-center gap-2 text-xs">
        <ChannelLabel channel={comment.channel} />
        <span aria-hidden="true" className="text-muted">·</span>
        <b className="truncate font-semibold">{comment.author_name}</b>
        <span className="shrink-0 text-muted" title={formatAbsolute(comment.published_at)}>
          {formatRelative(comment.published_at)}
        </span>
        {comment.post_title && <span className="min-w-0 truncate text-muted">zu „{comment.post_title}“</span>}
        <span className="ml-auto flex shrink-0 items-center gap-1.5">
          {comment.sentiment && <Badge tone={SENTIMENT_TONE[comment.sentiment]}>{SENTIMENT_LABEL[comment.sentiment]}</Badge>}
          {comment.answered && <Badge tone="success">beantwortet</Badge>}
          {comment.hidden && <Badge tone="warning">ausgeblendet</Badge>}
          {menu.length > 0 && <ActionMenu label="Aktionen für den Kommentar" trigger={<Ellipsis />} items={menu} triggerClassName="size-6" />}
        </span>
      </div>
      <p className="text-sm break-words whitespace-pre-wrap">{comment.text}</p>
      <div className="flex flex-wrap items-center gap-1.5 text-xs text-muted">
        <span className="flex items-center gap-1" title="Likes">
          <Heart aria-hidden="true" className="size-3" />
          {formatNumber(comment.like_count)}
        </span>
        {comment.reply_count > 0 && <span>{plural(comment.reply_count, 'Antwort', 'Antworten')}</span>}
        <span className="ml-auto flex gap-1">
          {canModerate && (
            <Button size="sm" variant="ghost" onClick={() => setReplying((r) => !r)}>
              <Reply />
              Antworten
            </Button>
          )}
          {canModerate && (
            <Button size="sm" variant="ghost" disabled={done.isPending} onClick={() => done.mutate(!comment.done_at)}>
              {comment.done_at ? <Undo2 /> : <Check />}
              {comment.done_at ? 'Wieder offen' : 'Erledigt'}
            </Button>
          )}
        </span>
      </div>
      {replying && (
        <div className="flex flex-col gap-1.5">
          <Textarea
            rows={2}
            autoFocus
            maxLength={INBOX_REPLY_MAX}
            value={text}
            aria-label={`Antwort an ${comment.author_name}`}
            placeholder={`Antwort als ${comment.channel.display_name}…`}
            onChange={(e) => setText(e.target.value)}
          />
          <div className="flex items-center justify-end gap-1.5">
            <span className="mr-auto text-micro text-muted">Wird öffentlich als Kanal gepostet.</span>
            <Button size="sm" onClick={() => setReplying(false)}>
              <X />
              Abbrechen
            </Button>
            <Button size="sm" variant="primary" disabled={!text.trim() || reply.isPending} onClick={() => reply.mutate()}>
              {reply.isPending ? <Spinner /> : <Send />}
              Antworten
            </Button>
          </div>
        </div>
      )}
    </li>
  );
}

export function Inbox() {
  const { me } = useSession();
  const { route, navigate } = useRouter();
  const { toast, fail } = useToast();
  const postId = route.name === 'inbox' ? route.postId : undefined;
  const [status, setStatus] = useState<'open' | 'done' | 'all'>('open');
  const [unanswered, setUnanswered] = useState(false);
  const [channelId, setChannelId] = useState<string>(ALL);
  const [sentiment, setSentiment] = useState<string>(ALL);
  const [search, setSearch] = useState('');
  const q = useDebounced(search.trim(), 300);
  const [analysing, setAnalysing] = useState<{ done: number; total: number } | null>(null);
  const [syncing, setSyncing] = useState(false);

  const channels = useQuery({ queryKey: keys.channels, queryFn: hub.channels });
  const inboxChannels = (channels.data ?? []).filter((c) => c.platform !== 'tiktok' && canOnChannel(me, 'comment.view', c.id));
  const post = useQuery({ queryKey: keys.post(postId ?? ''), queryFn: () => hub.post(postId!), enabled: !!postId });

  const query: InboxQuery = {
    status,
    unanswered: unanswered || undefined,
    channel_id: channelId === ALL ? undefined : channelId,
    post_id: postId,
    sentiment: sentiment === ALL ? undefined : (sentiment as Sentiment | 'none'),
    q: q || undefined,
    limit: PAGE,
  };
  const list = useInfiniteQuery({
    queryKey: communityKeys.inbox(query),
    queryFn: ({ pageParam }) => community.inbox({ ...query, before: pageParam }),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => (last.length < PAGE ? undefined : last[last.length - 1]?.published_at),
    refetchInterval: 120_000,
  });
  const comments = useMemo(() => list.data?.pages.flat() ?? [], [list.data]);

  const sync = async () => {
    setSyncing(true);
    try {
      await community.syncInbox(channelId === ALL ? undefined : channelId);
      toast({ tone: 'success', title: 'Abruf gestartet', description: 'Neue Kommentare erscheinen in ein bis zwei Minuten.' });
      setTimeout(() => void queryClient.invalidateQueries({ queryKey: communityKeys.allInbox }), 45_000);
    } catch (err) {
      // 409: the channel was fetched less than 15 minutes ago.
      if (err instanceof HubError && err.status === 409) toast({ tone: 'info', title: 'Gerade erst abgerufen', description: err.message });
      else fail('Abruf fehlgeschlagen', err);
    } finally {
      setSyncing(false);
    }
  };

  const analyse = async () => {
    const todo = comments.filter((c) => !c.sentiment && canOnChannel(me, 'comment.moderate', c.channel.id));
    if (todo.length === 0) {
      toast({ tone: 'info', title: 'Nichts zu analysieren', description: 'Alle angezeigten Kommentare haben schon eine Stimmung.' });
      return;
    }
    try {
      const health = await localAi.health().catch(() => null);
      if (!health || !health.model_available) {
        toast({ tone: 'error', title: 'Lokale KI nicht bereit', description: LOCAL_AI_MISSING });
        return;
      }
      setAnalysing({ done: 0, total: todo.length });
      const labels: { id: string; sentiment: Sentiment }[] = [];
      for (let i = 0; i < todo.length; i += 25) {
        const batch = todo.slice(i, i + 25);
        const result = await localAi.classifyComments(batch.map((c) => ({ id: c.id, text: c.text.slice(0, 1000) })));
        labels.push(...result.map((r) => ({ id: r.id, sentiment: toHubSentiment(r.sentiment) })));
        setAnalysing({ done: Math.min(todo.length, i + batch.length), total: todo.length });
      }
      let updated = 0;
      for (let i = 0; i < labels.length; i += 500) updated += (await community.setSentiments(labels.slice(i, i + 500))).updated;
      void queryClient.invalidateQueries({ queryKey: communityKeys.allInbox });
      toast({ tone: 'success', title: 'Stimmung analysiert', description: `${plural(updated, 'Kommentar', 'Kommentare')} eingeordnet – lokal, ohne Cloud.` });
    } catch (err) {
      fail('Analyse fehlgeschlagen', err);
    } finally {
      setAnalysing(null);
    }
  };

  const canModerateAny = canAnywhere(me, 'comment.moderate');

  return (
    <>
      <Sidebar collapseKey="inbox" label="Filter">
        <SectionLabel className="mt-3">Status</SectionLabel>
        <div className="flex flex-col gap-2.5 px-3">
          <Segmented
            name="inbox-status"
            label="Status"
            value={status}
            onChange={setStatus}
            options={[
              { value: 'open', label: 'Offen' },
              { value: 'done', label: 'Erledigt' },
              { value: 'all', label: 'Alle' },
            ]}
          />
          <SwitchField label="Nur unbeantwortete" checked={unanswered} onChange={setUnanswered} />
        </div>
        <SectionLabel className="mt-2">Kanal</SectionLabel>
        <div className="px-3">
          <Select
            aria-label="Kanal"
            value={channelId}
            onChange={setChannelId}
            options={[{ value: ALL, label: 'Alle Kanäle' }, ...inboxChannels.map((c) => ({ value: c.id, label: <ChannelLabel channel={c} /> }))]}
          />
        </div>
        <SectionLabel className="mt-2">Stimmung</SectionLabel>
        <div className="px-3">
          <Select
            aria-label="Stimmung"
            value={sentiment}
            onChange={setSentiment}
            options={[
              { value: ALL, label: 'Alle' },
              ...(Object.keys(SENTIMENT_LABEL) as Sentiment[]).map((s) => ({ value: s, label: SENTIMENT_LABEL[s] })),
              { value: 'none', label: 'Noch nicht eingeordnet' },
            ]}
          />
        </div>
        <p className="mt-4 px-3 pb-4 text-xs text-muted">
          Fanout holt neue Kommentare stündlich von YouTube und Instagram. TikTok lässt Kommentare nicht auslesen – die stehen nur in der TikTok-App.
        </p>
      </Sidebar>
      <Main label="Kommentare" className="flex flex-col gap-3.5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h1 className="text-xl font-semibold">Kommentare</h1>
          <div className="flex items-center gap-2">
            {canModerateAny && (
              <Button onClick={() => void analyse()} disabled={!!analysing || comments.length === 0} title="Ordnet die angezeigten Kommentare mit der lokalen KI ein (positiv, neutral, negativ, Frage).">
                {analysing ? <Spinner /> : <Sparkles />}
                {analysing ? `Analysiere ${analysing.done}/${analysing.total}…` : 'Stimmung lokal analysieren'}
              </Button>
            )}
            {canModerateAny && (
              <Button onClick={() => void sync()} disabled={syncing}>
                {syncing ? <Spinner /> : <RefreshCw />}
                Jetzt abrufen
              </Button>
            )}
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <SearchField value={search} onChange={setSearch} placeholder="In Kommentaren suchen…" label="Kommentare durchsuchen" className="w-[320px]" />
          {postId && (
            <Chip className="gap-1.5">
              Post: {post.data?.title || 'Ohne Titel'}
              <button type="button" aria-label="Post-Filter entfernen" className="cursor-pointer border-0 bg-transparent p-0 text-muted" onClick={() => void navigate({ name: 'inbox' })}>
                <X className="size-3" />
              </button>
            </Chip>
          )}
        </div>
        {channels.data && inboxChannels.length === 0 && <Notice>Kein YouTube- oder Instagram-Kanal, dessen Kommentare du lesen darfst.</Notice>}
        <div className="overflow-hidden rounded-md border border-line bg-surface">
          {list.isPending ? (
            <LoadingState label="Kommentare werden geladen…" />
          ) : list.isError && !list.data ? (
            <ErrorState error={list.error} onRetry={() => void list.refetch()} title="Kommentare konnten nicht geladen werden" />
          ) : comments.length === 0 ? (
            <EmptyState icon={<MessagesSquare />} title={status === 'open' ? 'Alles beantwortet' : 'Keine Kommentare'} description="Mit den aktuellen Filtern gibt es hier nichts." />
          ) : (
            <ul className="-mt-px m-0 list-none p-0" aria-label="Kommentare">
              {comments.map((c) => (
                <CommentRow key={c.id} comment={c} canModerate={canOnChannel(me, 'comment.moderate', c.channel.id)} />
              ))}
            </ul>
          )}
        </div>
        {list.hasNextPage && (
          <Button className="self-center" onClick={() => void list.fetchNextPage()} disabled={list.isFetchingNextPage}>
            {list.isFetchingNextPage && <Spinner />}
            Ältere laden
          </Button>
        )}
      </Main>
    </>
  );
}
