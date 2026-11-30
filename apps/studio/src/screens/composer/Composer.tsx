import { plural } from '@fanout/ui/format';
import { Notice } from '@fanout/ui/components/notice';
import { ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { Button } from '@fanout/ui/components/button';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Textarea } from '@fanout/ui/components/input';
import { Segmented } from '@fanout/ui/components/misc';

import { cn } from '@fanout/ui/cn';
import { useNavigationGuard } from '@fanout/ui/navigation-guard';
import { useQueries, useQuery } from '@tanstack/react-query';
import { ArrowLeft, CalendarX2, Check, Copy, Ellipsis, PanelRight, Save, Send, ThumbsDown, Trash2, Upload, X } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { ActionMenu, type MenuAction } from '@fanout/ui/components/action-menu';
import { PostThumb } from '../../components/PostThumb';
import { Main } from '../../components/Shell';
import { ChannelLabel, PlatformIcon, StatusBadge } from '../../components/ui';
import { useConfirm } from '@fanout/ui/components/confirm';
import { aspectLabel, formatDuration, formatWhen } from '../../lib/format';
import { errorMessage, hub, type Channel, type Post, type PostInput, type TikTokCreatorInfo } from '../../lib/hub';
import { canAnywhere, canEditPost, canOnAll, canOnPost } from '../../lib/permissions';
import { effectiveTime, isActive, isEditableStatus } from '../../lib/posts';
import { invalidatePosts, keys, queryClient } from '../../lib/query';
import { LEAVE_MESSAGE, useRouter } from '../../lib/router';
import { useSession } from '../../lib/session';
import { useToast } from '@fanout/ui/components/toast';
import { AiToolsSection } from './ai/AiToolsSection';
import { ChannelsSection } from './ChannelsSection';
import { computeChecks, enabledTargets, fromPost, postScheduledAt, sameInput, toInput, type Draft } from './draft';
import { PlatformSection } from './PlatformSection';
import { PreviewDock } from './PreviewDock';
import { PublishSection, ScheduleSection } from './ScheduleSection';
import { TextSection } from './TextSection';
import { AUTO_LOAD_BYTES, usePlayback, VideoSection } from './VideoSection';
import { EditorWorkspace } from './editor/EditorWorkspace';
import { isPlainOriginal } from './editor/ops';
import { hubStoresProjects } from './editor/persistence';
import { usePublishRender } from './editor/RenderStep';
import { useYoutubeCaptions } from './editor/panels/subtitles/captions';
import { useEditorProject } from './editor/useEditorProject';
import { ReviewComments, useOpenReviewCount } from './comments/ReviewComments';
import { FormatSection } from './formats/FormatSection';
import { SeriesSection } from './planning/SeriesSection';
import { planning, planningKeys } from '../../lib/hub/planning';

export function Composer({ postId }: { postId: string }) {
  const post = useQuery({
    queryKey: keys.post(postId),
    queryFn: () => hub.post(postId),
    refetchInterval: (q) => {
      const p = q.state.data;
      return p && (isActive(p) || p.status === 'scheduled') ? 5_000 : false;
    },
  });
  const { navigate } = useRouter();

  if (post.isPending) return <Main><LoadingState label="Post wird geladen…" /></Main>;
  if (post.isError)
    return (
      <Main>
        <Button variant="ghost" onClick={() => void navigate({ name: 'library' })}>
          <ArrowLeft />
          Zur Bibliothek
        </Button>
        <ErrorState error={post.error} onRetry={() => void post.refetch()} title="Post konnte nicht geladen werden" />
      </Main>
    );
  return <Editor post={post.data} />;
}

type Busy = null | 'save' | 'submit' | 'approve' | 'reject' | 'schedule' | 'unschedule' | 'delete' | 'duplicate';

function Editor({ post }: { post: Post }) {
  const { me } = useSession();
  const { navigate } = useRouter();
  const confirm = useConfirm();
  const { toast, fail } = useToast();
  const [baseline, setBaseline] = useState<Draft>(() => fromPost(post));
  const [draft, setDraft] = useState<Draft>(baseline);
  const [busy, setBusy] = useState<Busy>(null);
  const [rejectOpen, setRejectOpen] = useState(false);
  const [rejectReason, setRejectReason] = useState('');
  const [dockOpen, setDockOpen] = useState(true);
  const [activeSection, setActiveSection] = useState('sec-video');
  const [mode, setMode] = useState<'post' | 'edit'>('post');
  const [hubIssue, setHubIssue] = useState<string | null>(null);
  const openComments = useOpenReviewCount(post.id, post.open_comment_count);
  const stackRef = useRef<HTMLDivElement>(null);
  const editor = useEditorProject(post);
  const publishRender = usePublishRender();
  const youtubeCaptions = useYoutubeCaptions();

  const draftDirty = !sameInput(draft, baseline);
  const dirty = draftDirty || editor.dirty;
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;

  useNavigationGuard(dirty, LEAVE_MESSAGE);

  // Server updates (polling while publishing, other editors) replace the form when nothing is pending locally.
  const lastSeen = useRef(post.updated_at + post.status);
  useEffect(() => {
    const stamp = post.updated_at + post.status;
    if (stamp === lastSeen.current) return;
    lastSeen.current = stamp;
    if (!dirtyRef.current) {
      const next = fromPost(post);
      setBaseline(next);
      setDraft(next);
      editor.sync(post);
    }
  }, [post, editor]);

  const update = useCallback((fn: (d: Draft) => Draft) => setDraft((d) => fn(d)), []);

  const channels = useQuery({ queryKey: keys.channels, queryFn: hub.channels });
  const campaigns = useQuery({ queryKey: keys.campaigns, queryFn: hub.campaigns });

  // Channel status (expiring/expired) comes from the channel list.
  const view = useMemo<Draft>(() => {
    const byId = new Map<string, Channel>((channels.data ?? []).map((c) => [c.id, c]));
    const targets = Object.fromEntries(
      Object.entries(draft.targets).map(([id, t]) => [id, byId.has(id) ? { ...t, channel: { ...t.channel, status: byId.get(id)!.status } } : t]),
    );
    return { ...draft, targets };
  }, [draft, channels.data]);

  const tiktokIds = enabledTargets(draft)
    .filter((t) => t.channel.platform === 'tiktok')
    .map((t) => t.channel.id);
  const creatorQueries = useQueries({
    queries: tiktokIds.map((id) => ({
      queryKey: keys.creatorInfo(id),
      queryFn: () => hub.tiktokCreatorInfo(id),
      staleTime: 5 * 60_000,
    })),
  });
  const creatorInfo: Record<string, TikTokCreatorInfo | undefined> = {};
  const creatorState: Record<string, { data?: TikTokCreatorInfo; error: unknown; loading: boolean; refetch: () => void }> = {};
  tiktokIds.forEach((id, i) => {
    const q = creatorQueries[i]!;
    creatorInfo[id] = q.data;
    creatorState[id] = { data: q.data, error: q.error, loading: q.isPending, refetch: () => void q.refetch() };
  });

  const checks = computeChecks(view, creatorInfo, { schedule: isEditableStatus(post) });
  const errors = checks.filter((c) => c.level === 'error');

  const playback = usePlayback(draft.media, !!draft.media && draft.media.size <= AUTO_LOAD_BYTES);

  // ---- permissions
  const targetIds = enabledTargets(draft).map((t) => t.channel.id);
  const savedIds = post.targets.map((t) => t.channel.id);
  const editableStatus = isEditableStatus(post);
  const canEdit = editableStatus && canEditPost(me, post);
  const readOnly = !canEdit;
  const canSubmit = post.status === 'draft' && canOnPost(me, 'post.submit', post, savedIds);
  const canApprove = (post.status === 'draft' || post.status === 'in_review') && canOnPost(me, 'post.approve', post, savedIds);
  const canReject = post.status === 'in_review' && canOnPost(me, 'post.approve', post, savedIds);
  const canSchedule =
    editableStatus && targetIds.length > 0 && canOnAll(me, 'post.publish', targetIds) && (post.status === 'approved' || canOnAll(me, 'post.approve', targetIds));
  const canUnschedule = post.status === 'scheduled' && canOnPost(me, 'post.publish', post, savedIds);
  const canDelete = post.status !== 'publishing' && canOnPost(me, 'post.delete', post, savedIds);
  const canDuplicate = canAnywhere(me, 'post.create');

  // ---- actions
  const adopt = (next: Post) => {
    queryClient.setQueryData(keys.post(next.id), next);
    lastSeen.current = next.updated_at + next.status;
    const fresh = fromPost(next);
    // Keep purely local choices (schedule mode, per-platform switch) as long as they describe the same data.
    const merged: Draft = { ...fresh, perPlatformText: draft.perPlatformText || fresh.perPlatformText, mode: draft.mode, sharedAt: fresh.sharedAt ?? draft.sharedAt };
    const settled = sameInput(merged, fresh) ? merged : fresh;
    setBaseline(settled);
    setDraft(settled);
    invalidatePosts(next.id);
  };

  /** Saves form and editor project (plus `extra` fields, e.g. the rendered media) when anything changed. */
  const saveIfDirty = async (extra: Partial<PostInput> = {}): Promise<Post> => {
    if (!canEdit) return post;
    const hasExtra = Object.keys(extra).length > 0;
    // Only the project changed and this Hub cannot store it: keep it locally, no update needed.
    if (!draftDirty && !hasExtra && editor.saveLocally(post)) return post;
    if (!dirtyRef.current && !hasExtra) return post;
    const saved = await hub.updatePost(post.id, { ...toInput(draft), ...editor.forSave(), ...extra });
    editor.afterSave(saved);
    adopt(saved);
    return saved;
  };

  const run = async (kind: Exclude<Busy, null>, fn: () => Promise<void>, failTitle: string) => {
    setBusy(kind);
    try {
      await fn();
    } catch (err) {
      fail(failTitle, err);
    } finally {
      setBusy(null);
    }
  };

  const save = () =>
    run(
      'save',
      async () => {
        const wasApproved = post.status === 'approved';
        await saveIfDirty();
        toast({ tone: 'success', title: 'Gespeichert', description: wasApproved ? 'Der Post ist wieder ein Entwurf und braucht eine neue Freigabe.' : undefined });
      },
      'Speichern fehlgeschlagen',
    );

  const submit = () =>
    run(
      'submit',
      async () => {
        await saveIfDirty();
        adopt(await hub.submitPost(post.id));
        toast({ tone: 'success', title: 'Zur Freigabe eingereicht' });
      },
      'Einreichen fehlgeschlagen',
    );

  const approve = () =>
    run(
      'approve',
      async () => {
        await saveIfDirty();
        adopt(await hub.approvePost(post.id));
        toast({ tone: 'success', title: 'Freigegeben' });
      },
      'Freigabe fehlgeschlagen',
    );

  const reject = () =>
    run(
      'reject',
      async () => {
        adopt(await hub.rejectPost(post.id, rejectReason.trim() || undefined));
        setRejectOpen(false);
        setRejectReason('');
        toast({ tone: 'success', title: 'Abgelehnt – zurück an den Entwurf' });
      },
      'Ablehnen fehlgeschlagen',
    );

  const schedule = async () => {
    if (errors.length > 0) {
      toast({ tone: 'error', title: 'Noch nicht bereit', description: errors[0]!.text });
      setDockOpen(true);
      return;
    }
    const at = draft.mode === 'now' ? null : postScheduledAt(draft);
    if (draft.mode === 'now') {
      const ok = await confirm({
        title: 'Jetzt veröffentlichen?',
        description: `Der Post geht sofort an ${plural(enabledTargets(draft).length, 'Kanal', 'Kanäle')}. Der Hub lädt das Video jetzt hoch und veröffentlicht es direkt.`,
        confirmLabel: 'Jetzt veröffentlichen',
      });
      if (!ok) return;
    }
    // An edited video is rendered per platform and uploaded before the post is handed to the Hub.
    let extra: Partial<PostInput> = {};
    const project = editor.store.project;
    if (project && !isPlainOriginal(project, draft.media?.id ?? null, draft.media?.duration_ms ?? null)) {
      const targetList = enabledTargets(draft);
      // The Hub's answer for a post with targets shows whether it keeps a file per target: save new targets first.
      let base = post;
      if (post.targets.length === 0 && targetList.length > 0) {
        try {
          base = await saveIfDirty();
        } catch (err) {
          fail('Speichern fehlgeschlagen', err);
          return;
        }
      }
      const prepared = await publishRender.prepare({
        post: base,
        project,
        trust: editor.trust,
        targets: targetList.map((t) => ({ channelId: t.channel.id, platform: t.channel.platform, label: t.channel.display_name })),
      });
      if (!prepared) return;
      const ownFileChanged = (channelId: string) =>
        (prepared.perTarget?.[channelId] ?? null) !== (base.targets.find((t) => t.channel.id === channelId)?.media_id ?? null);
      const changes = prepared.media.id !== base.media?.id || (!!prepared.perTarget && targetList.some((t) => ownFileChanged(t.channel.id)));
      if (changes && base.status === 'approved' && !canOnPost(me, 'post.approve', post, targetIds)) {
        toast({
          tone: 'error',
          title: 'Neue Freigabe nötig',
          description: 'Das bearbeitete Video weicht von der freigegebenen Fassung ab. Bitte speichern und erneut zur Freigabe einreichen.',
        });
        return;
      }
      if (changes) {
        extra = {
          media_id: prepared.media.id,
          ...(prepared.perTarget ? { targets: toInput(draft).targets.map((t) => ({ ...t, media_id: prepared.perTarget![t.channel_id] ?? null })) } : {}),
        };
      }
    }
    // The editor's subtitles go to YouTube as a caption track (an approved post keeps its options).
    if (post.status !== 'approved' || canOnPost(me, 'post.approve', post, targetIds)) {
      try {
        const captioned = await youtubeCaptions({
          project,
          trust: editor.trust,
          inputs: extra.targets ?? toInput(draft).targets,
          platformOf: (id) => draft.targets[id]?.channel.platform,
        });
        if (captioned) extra = { ...extra, targets: captioned };
      } catch (err) {
        fail('Untertitel für YouTube konnten nicht vorbereitet werden', err);
        return;
      }
    }
    await run(
      'schedule',
      async () => {
        await saveIfDirty(extra);
        try {
          adopt(await hub.schedulePost(post.id, at));
          setHubIssue(null);
        } catch (err) {
          // Platform rules for pictures and community posts are shown in the format card too.
          setHubIssue(errorMessage(err));
          throw err;
        }
        toast({ tone: 'success', title: at ? `Geplant für ${formatWhen(at)}` : 'Wird veröffentlicht' });
      },
      'Planen fehlgeschlagen',
    );
  };

  const unschedule = () =>
    run(
      'unschedule',
      async () => {
        adopt(await hub.unschedulePost(post.id));
        toast({ tone: 'success', title: 'Planung aufgehoben', description: 'Bereits hochgeladene Ziele bleiben unverändert.' });
      },
      'Planung konnte nicht aufgehoben werden',
    );

  const remove = async () => {
    const ok = await confirm({
      title: 'Post löschen?',
      description: `„${post.title || 'Ohne Titel'}“ wird im Hub gelöscht. Bereits veröffentlichte Videos bleiben auf den Plattformen.`,
      confirmLabel: 'Löschen',
      danger: true,
    });
    if (!ok) return;
    await run(
      'delete',
      async () => {
        await hub.deletePost(post.id);
        invalidatePosts();
        queryClient.removeQueries({ queryKey: keys.post(post.id) });
        toast({ tone: 'success', title: 'Post gelöscht' });
        await navigate({ name: 'library' }, { force: true });
      },
      'Löschen fehlgeschlagen',
    );
  };

  const duplicate = async () => {
    // The copy is made from what is on screen. Unsaved edits are saved first, so the original and the copy
    // do not silently differ and leaving for the copy needs no "discard changes?" question.
    if (dirtyRef.current && canEdit) {
      const ok = await confirm({
        title: 'Erst speichern, dann duplizieren?',
        description:
          post.status === 'approved'
            ? 'Der Post hat ungespeicherte Änderungen. Speichern setzt ihn auf „Entwurf“ zurück; die Kopie übernimmt den aktuellen Stand.'
            : 'Der Post hat ungespeicherte Änderungen. Sie werden gespeichert, die Kopie übernimmt den aktuellen Stand.',
        confirmLabel: 'Speichern und duplizieren',
      });
      if (!ok) return;
    }
    await run(
      'duplicate',
      async () => {
        await saveIfDirty();
        const input = toInput(draft);
        const copy = await hub.createPost({ ...input, title: `${draft.title} (Kopie)`.slice(0, 100), scheduled_at: null, targets: input.targets.map((t) => ({ ...t, scheduled_at: null })) });
        invalidatePosts();
        toast({ tone: 'success', title: 'Kopie angelegt', description: copy.title });
        await navigate({ name: 'composer', postId: copy.id });
      },
      'Duplizieren fehlgeschlagen',
    );
  };

  // Ctrl+S saves.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
        e.preventDefault();
        if (canEdit && dirtyRef.current && !busy) void save();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  // Highlight the section in view.
  useEffect(() => {
    const root = stackRef.current?.closest('main');
    if (!root) return;
    const observer = new IntersectionObserver(
      (entries) => {
        const visible = entries.filter((e) => e.isIntersecting).sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top)[0];
        if (visible) setActiveSection(visible.target.id);
      },
      { root, rootMargin: '0px 0px -60% 0px' },
    );
    root.querySelectorAll('section[id^="sec-"]').forEach((el) => observer.observe(el));
    return () => observer.disconnect();
  }, [draft.targets, post.status]);

  // ---- header data
  const time = effectiveTime(post);
  const targets = enabledTargets(draft);
  const media = draft.media;
  const statusText =
    post.status === 'scheduled' && time ? `Geplant · ${formatWhen(time)}` : post.status === 'published' && time ? `Live seit ${formatWhen(time)}` : undefined;
  const showPublish = !editableStatus;

  // Same query as SeriesSection, which shows its card whenever the Hub has series (not only when one is chosen).
  const seriesList = useQuery({ queryKey: planningKeys.series, queryFn: () => planning.series(), staleTime: 60_000 });
  const showSeries = !!draft.seriesId || (seriesList.data?.length ?? 0) > 0;
  const sections: { id: string; label: ReactNode; count?: number; sub?: boolean }[] = [
    ...(showPublish ? [{ id: 'sec-publish', label: 'Veröffentlichung' }] : []),
    { id: 'sec-format', label: 'Format' },
    ...(draft.kind === 'video' ? [{ id: 'sec-video', label: 'Video' }] : []),
    { id: 'sec-text', label: 'Texte' },
    ...(draft.media ? [{ id: 'sec-ai', label: 'KI-Werkzeuge' }] : []),
    ...(showSeries ? [{ id: 'sec-series', label: 'Serie & Folge' }] : []),
    { id: 'sec-channels', label: 'Kanäle', count: targets.length },
    { id: 'sec-platforms', label: 'Plattformen' },
    ...targets.map((t) => ({ id: `sec-platform-${t.channel.id}`, label: <ChannelLabel channel={t.channel} />, sub: true })),
    { id: 'sec-schedule', label: 'Zeitplan' },
  ];

  const moreActions: MenuAction[] = [
    ...(canDuplicate ? [{ label: 'Duplizieren', icon: <Copy />, onSelect: () => void duplicate() }] : []),
    ...(canDelete ? [{ label: 'Löschen', icon: <Trash2 />, onSelect: () => void remove(), danger: true }] : []),
  ];

  const spin = (kind: Busy, icon: ReactNode) => (busy === kind ? <Spinner /> : icon);

  return (
    <>
      <Main label="Post bearbeiten" className={cn('flex flex-col gap-5', mode === 'edit' ? 'pb-5' : 'pb-16')}>
        <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-3">
          <div className="flex min-w-[280px] flex-1 items-start gap-3.5">
            <Button variant="ghost" size="icon" aria-label="Zurück zur Bibliothek" onClick={() => void navigate({ name: 'library' })}>
              <ArrowLeft />
            </Button>
            <PostThumb post={{ id: post.id, media, cover: draft.cover }} className="size-11 shrink-0" showMeta={false} />
            <div className="flex min-w-0 flex-col gap-1">
              <div className="flex min-w-0 items-center gap-2.5">
                <h1 className="truncate text-xl font-semibold" title={`Post-ID ${post.id}`}>
                  {draft.title || 'Ohne Titel'}
                </h1>
                <StatusBadge status={post.status}>{statusText}</StatusBadge>
                {dirty && <span className="text-xs font-semibold text-warning">Ungespeichert</span>}
              </div>
              <div className="flex flex-wrap items-center gap-2 text-xs text-muted">
                {draft.campaign && (
                  <>
                    <span>{draft.campaign}</span>
                    <span aria-hidden="true">·</span>
                  </>
                )}
                {media && (
                  <>
                    <span>{[formatDuration(media.duration_ms), aspectLabel(media.width, media.height)].filter((x) => x && x !== '–').join(' · ')}</span>
                    <span aria-hidden="true">·</span>
                  </>
                )}
                <span className="flex items-center gap-1.5">
                  {[...new Set(targets.map((t) => t.channel.platform))].map((p) => (
                    <PlatformIcon key={p} platform={p} label />
                  ))}
                  {plural(targets.length, 'Kanal', 'Kanäle')}
                </span>
                <span aria-hidden="true">·</span>
                <span>{post.approved_by ? `freigegeben von ${post.approved_by.name}` : `erstellt von ${post.created_by.name}`}</span>
              </div>
            </div>
          </div>
          <div className="flex shrink-0 flex-wrap items-center justify-end gap-2">
            <Segmented
              name="composer-mode"
              label="Ansicht"
              value={mode}
              onChange={setMode}
              options={[
                { value: 'post', label: 'Beitrag' },
                { value: 'edit', label: 'Bearbeiten' },
              ]}
            />
            {canEdit && (
              <Button onClick={() => void save()} disabled={!dirty || !!busy || publishRender.busy}>
                {spin('save', <Save />)}
                Speichern
              </Button>
            )}
            {canSubmit && (
              <Button onClick={() => void submit()} disabled={!!busy}>
                {spin('submit', <Upload />)}
                Zur Freigabe
              </Button>
            )}
            {canReject && (
              <Button variant="danger" onClick={() => setRejectOpen(true)} disabled={!!busy}>
                {spin('reject', <ThumbsDown />)}
                Ablehnen
              </Button>
            )}
            {canApprove && (
              <Button onClick={() => void approve()} disabled={!!busy}>
                {spin('approve', <Check />)}
                Freigeben
              </Button>
            )}
            {canUnschedule && (
              <Button onClick={() => void unschedule()} disabled={!!busy}>
                {spin('unschedule', <CalendarX2 />)}
                Planung aufheben
              </Button>
            )}
            {canSchedule && (
              <Button variant="primary" onClick={() => void schedule()} disabled={!!busy} title={errors[0]?.text}>
                {spin('schedule', <Send />)}
                {draft.mode === 'now' ? 'Jetzt veröffentlichen' : 'Planen'}
              </Button>
            )}
            {!dockOpen && mode === 'post' && (
              <Button variant="ghost" size="icon" aria-label="Vorschau und Checks einblenden" onClick={() => setDockOpen(true)}>
                <PanelRight />
              </Button>
            )}
            {moreActions.length > 0 && <ActionMenu label="Weitere Aktionen" trigger={<Ellipsis />} items={moreActions} />}
          </div>
        </div>

        {post.status === 'approved' && canEdit && dirty && (
          <Notice tone="warning">
            <b>Freigegebener Post.</b> Speichern setzt ihn auf „Entwurf“ zurück – danach ist eine neue Freigabe nötig.
          </Notice>
        )}
        {!canEdit && editableStatus && <Notice>Du kannst diesen Post ansehen, aber nicht bearbeiten.</Notice>}
        {post.status === 'scheduled' && (
          <Notice>
            <b>Geplant.</b> Zum Bearbeiten zuerst „Planung aufheben“. YouTube-Ziele, die schon hochgeladen sind, bleiben dabei erhalten.
          </Notice>
        )}
        {mode === 'edit' && !hubStoresProjects(post) && (
          <Notice>Dieser Hub speichert Bearbeitungen noch nicht – sie bleiben vorerst auf diesem Computer und werden später mitgeschickt.</Notice>
        )}

        {mode === 'edit' ? (
          <EditorWorkspace
            editor={editor}
            post={post}
            media={draft.media}
            readOnly={readOnly}
            channelIds={enabledTargets(draft).map((t) => t.channel.id)}
          />
        ) : (
        <div className="flex items-start gap-6">
          <nav aria-label="Abschnitte" className="sticky top-0 hidden w-[170px] shrink-0 flex-col gap-0.5 xl:flex">
            {sections.map((s) => (
              <button
                key={s.id}
                type="button"
                aria-current={activeSection === s.id ? 'true' : undefined}
                onClick={() => document.getElementById(s.id)?.scrollIntoView({ behavior: 'smooth', block: 'start' })}
                className={cn(
                  'flex h-7.5 min-w-0 cursor-pointer items-center gap-2 rounded-sm border-0 bg-transparent px-2.5 text-left text-sm text-muted hover:bg-surface-raised hover:text-text',
                  s.sub && 'pl-5.5 text-xs',
                  activeSection === s.id && 'bg-surface-raised font-semibold text-text shadow-[inset_2px_0_0_var(--accent)]',
                )}
              >
                <span className="min-w-0 truncate">{s.label}</span>
                {s.count !== undefined && <span className="ml-auto font-mono text-[11.5px] font-normal text-muted">{s.count}</span>}
              </button>
            ))}
          </nav>
          <div ref={stackRef} className="flex min-w-0 flex-1 flex-col gap-4">
            {showPublish && <PublishSection post={post} me={me} />}
            <FormatSection draft={view} update={update} readOnly={readOnly} hubMessage={hubIssue} />
            {draft.kind === 'video' && (
            <VideoSection
              media={draft.media}
              cover={draft.cover}
              readOnly={readOnly}
              playback={playback}
              onMediaChange={(m) => update((d) => ({ ...d, media: m, cover: null }))}
              onCoverChange={(cover) => update((d) => ({ ...d, cover }))}
            />
            )}
            <TextSection
              draft={draft}
              update={update}
              readOnly={readOnly}
              campaigns={campaigns.data?.map((c) => c.name) ?? []}
              canWriteTemplates={canAnywhere(me, 'post.create')}
              project={editor.store.project}
            />
            <AiToolsSection post={post} draft={draft} update={update} readOnly={readOnly} me={me} />
            <SeriesSection postId={post.id} draft={draft} update={update} readOnly={readOnly} />
            <ChannelsSection
              channels={channels.data}
              loading={channels.isPending}
              error={channels.error}
              onRetry={() => void channels.refetch()}
              draft={view}
              update={update}
              readOnly={readOnly}
              me={me}
              creatorInfo={creatorInfo}
            />
            <PlatformSection draft={view} update={update} readOnly={readOnly} creatorInfo={creatorState} />
            <ScheduleSection draft={view} update={update} readOnly={readOnly} />
          </div>
        </div>
        )}
      </Main>
      {dockOpen && mode === 'post' && (
        <PreviewDock
          draft={view}
          checks={checks}
          playbackSrc={playback.src}
          onClose={() => setDockOpen(false)}
          comments={{ open: openComments, panel: <ReviewComments post={post} me={me} onNeedPlayer={playback.request} /> }}
        />
      )}
      {publishRender.dialog}

      <Dialog
        open={rejectOpen}
        onOpenChange={setRejectOpen}
        title="Post ablehnen"
        description="Der Post geht zurück an den Entwurf. Eine Begründung hilft beim Überarbeiten."
        footer={
          <>
            <Button onClick={() => setRejectOpen(false)}>
              <X />
              Abbrechen
            </Button>
            <Button variant="danger" onClick={() => void reject()} disabled={busy === 'reject'}>
              {spin('reject', <ThumbsDown />)}
              Ablehnen
            </Button>
          </>
        }
      >
        <Field label="Begründung (optional)" htmlFor="reject-reason">
          <Textarea id="reject-reason" rows={4} value={rejectReason} onChange={(e) => setRejectReason(e.target.value)} autoFocus />
        </Field>
      </Dialog>
    </>
  );
}
