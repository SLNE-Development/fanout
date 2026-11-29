import { formatDateTime, formatTime } from '@fanout/ui/format';
import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { DatePicker, TimePicker } from '@fanout/ui/components/date-time';
import { Segmented } from '@fanout/ui/components/misc';
import { Select } from '@fanout/ui/components/select';
import { cn } from '@fanout/ui/cn';
import { useMutation } from '@tanstack/react-query';
import { openUrl } from '@tauri-apps/plugin-opener';
import { ExternalLink, RotateCcw } from 'lucide-react';
import { useEffect, useId, useState, type ReactNode } from 'react';
import { ChannelLabel, FieldHead, PlatformLabel } from '../../components/ui';
import { useConfirm } from '@fanout/ui/components/confirm';
import { TARGET_STATUS, YOUTUBE_PRIVACY } from '../../lib/constants';
import { formatWhen, fromLocalInputs, timeZoneName, toLocalInputs, toRfc3339 } from '../../lib/format';
import { hub, type Me, type Post, type Target, type YouTubeOptions, type YouTubePrivacy } from '../../lib/hub';
import { canOnChannel } from '../../lib/permissions';
import { invalidatePosts, keys, queryClient } from '../../lib/query';
import { useToast } from '@fanout/ui/components/toast';
import { enabledTargets, type Draft, type ScheduleMode, type TargetDraft } from './draft';
import { FirstCommentStatus } from './platforms/FirstCommentField';
import { BestTimeSuggestions } from './planning/BestTimeSuggestions';

/** Next full hour (local), used as default when switching to a scheduled mode. */
function nextHour(): string {
  const d = new Date();
  d.setHours(d.getHours() + 1, 0, 0, 0);
  return toRfc3339(d);
}

/** Date + time inputs for one timestamp in the local time zone. */
function DateTimeInputs({
  value,
  onChange,
  disabled,
  label,
  compact,
}: {
  value: string | null;
  onChange: (iso: string | null) => void;
  disabled?: boolean;
  label?: string;
  compact?: boolean;
}) {
  const [local, setLocal] = useState(() => toLocalInputs(value));
  const ids = { date: useId(), time: useId() };

  useEffect(() => {
    // Follow external changes (reset, reload, a cleared time) without clobbering a half-entered value: when the
    // value becomes null, only a complete local value is cleared – a date without a time yet stays.
    const shown = fromLocalInputs(local.date, local.time);
    if (shown !== value && (value !== null || shown !== null)) setLocal(toLocalInputs(value));
  }, [value]);

  const change = (next: { date: string; time: string }) => {
    setLocal(next);
    onChange(fromLocalInputs(next.date, next.time));
  };

  return (
    <>
      <div className="flex min-w-0 flex-col gap-1.5">
        {!compact && <FieldHead label="Datum" htmlFor={ids.date} />}
        <DatePicker
          id={ids.date}
          aria-label={compact ? `Datum ${label ?? ''}` : undefined}
          value={local.date}
          min={new Date()}
          readOnly={disabled}
          onChange={(date) => change({ ...local, date })}
        />
      </div>
      <div className="flex min-w-0 flex-col gap-1.5">
        {!compact && <FieldHead label="Uhrzeit" htmlFor={ids.time} />}
        <TimePicker
          id={ids.time}
          aria-label={compact ? `Uhrzeit ${label ?? ''}` : undefined}
          value={local.time}
          readOnly={disabled}
          onChange={(time) => change({ ...local, time })}
        />
      </div>
    </>
  );
}

/** What happens per platform, in plain words; the technical mechanism is only a tooltip. */
function explanation(draft: Draft, t: TargetDraft): { text: ReactNode; detail: string } {
  const at = draft.mode === 'shared' ? draft.sharedAt : draft.mode === 'per_channel' ? t.scheduledAt : null;
  const when = at ? <b>{formatWhen(at)}</b> : null;
  if (t.channel.platform === 'youtube') {
    return draft.mode === 'now'
      ? { text: 'Der Hub lädt sofort hoch und veröffentlicht direkt.', detail: 'YouTube: videos.insert' }
      : { text: <>Wird beim Planen schon privat hochgeladen · YouTube schaltet es {when ?? 'zum Termin'} frei</>, detail: 'YouTube: status.publishAt' };
  }
  if (t.channel.platform === 'tiktok') {
    return draft.mode === 'now'
      ? { text: 'Der Hub lädt sofort hoch und postet.', detail: 'Hub-Zeitplan' }
      : { text: <>Der Hub lädt hoch und postet {when ?? 'zum Termin'}</>, detail: 'Hub-Zeitplan' };
  }
  return draft.mode === 'now'
    ? { text: 'Der Hub bereitet das Video vor und veröffentlicht sofort.', detail: 'Hub-Zeitplan · Instagram-Container' }
    : { text: <>Der Hub bereitet das Video vorher vor und veröffentlicht {when ?? 'zum Termin'}</>, detail: 'Hub-Zeitplan · Instagram-Container' };
}

export function ScheduleSection({ draft, update, readOnly }: { draft: Draft; update: (fn: (d: Draft) => Draft) => void; readOnly: boolean }) {
  const targets = enabledTargets(draft);
  const tz = timeZoneName();

  const setMode = (mode: ScheduleMode) =>
    update((d) => {
      if (mode === 'shared') return { ...d, mode, sharedAt: d.sharedAt ?? nextHour() };
      if (mode === 'per_channel') {
        const fallback = d.sharedAt ?? nextHour();
        const ts = Object.fromEntries(Object.entries(d.targets).map(([id, t]) => [id, { ...t, scheduledAt: t.scheduledAt ?? fallback }]));
        return { ...d, mode, targets: ts };
      }
      return { ...d, mode };
    });

  return (
    <Card id="sec-schedule" aria-labelledby="sec-schedule-title">
      <CardHeader
        title={<span id="sec-schedule-title">Zeitplan</span>}
        actions={
          <Segmented
            name="schedule-mode"
            label="Zeitplan"
            className={cn(readOnly && 'pointer-events-none opacity-60')}
            value={draft.mode}
            onChange={(mode) => !readOnly && setMode(mode)}
            options={[
              { value: 'now', label: 'Sofort' },
              { value: 'shared', label: 'Gemeinsamer Zeitpunkt' },
              { value: 'per_channel', label: 'Pro Kanal' },
            ]}
          />
        }
      />
      <CardBody className="flex flex-col gap-4">
        {draft.mode === 'shared' && (
          <div className="grid grid-cols-3 gap-x-4 gap-y-3.5">
            <DateTimeInputs value={draft.sharedAt} disabled={readOnly} onChange={(iso) => update((d) => ({ ...d, sharedAt: iso }))} />
            <div className="flex min-w-0 flex-col gap-1.5">
              <span className="text-ui font-semibold">Zeitzone</span>
              <span className="flex h-7.5 items-center text-sm text-muted">{tz}</span>
            </div>
          </div>
        )}
        {draft.mode === 'per_channel' && (
          <div className="flex flex-col gap-2">
            <span className="text-xs text-muted">Zeiten in {tz}</span>
            {targets.map((t) => (
              <div key={t.channel.id} className="grid grid-cols-[180px_minmax(0,1fr)_minmax(0,1fr)] items-center gap-3">
                <ChannelLabel channel={t.channel} bold className="text-sm" />
                <DateTimeInputs
                  compact
                  label={t.channel.display_name}
                  value={t.scheduledAt}
                  disabled={readOnly}
                  onChange={(iso) => update((d) => ({ ...d, targets: { ...d.targets, [t.channel.id]: { ...d.targets[t.channel.id]!, scheduledAt: iso } } }))}
                />
              </div>
            ))}
            {targets.length === 0 && <span className="text-xs text-muted">Wähle zuerst Kanäle aus.</span>}
          </div>
        )}
        {draft.mode === 'now' && <p className="text-xs text-muted">„Jetzt veröffentlichen“ übergibt den Post sofort an den Hub.</p>}
        {!readOnly && <BestTimeSuggestions draft={draft} update={update} />}
        {targets.length > 0 && (
          <div className="overflow-hidden rounded-[5px] border border-line">
            {targets.map((t, i) => {
              const e = explanation(draft, t);
              return (
                <div key={t.channel.id} className={cn('flex min-w-0 items-center gap-3 px-3.5 py-2.5', i > 0 && 'border-t border-line')} title={e.detail}>
                  <PlatformLabel platform={t.channel.platform} className="w-[110px] shrink-0 font-semibold" />
                  <span className="min-w-0 flex-1 text-xs [&_b]:font-semibold">{e.text}</span>
                </div>
              );
            })}
          </div>
        )}
      </CardBody>
    </Card>
  );
}

// ---------------------------------------------------------------------------------------------------------
// After scheduling / publishing
// ---------------------------------------------------------------------------------------------------------

/** Replaces one target's YouTube privacy in the cached post (optimistic update and rollback). */
function setCachedPrivacy(postId: string, targetId: string, privacy: YouTubePrivacy) {
  queryClient.setQueryData<Post>(keys.post(postId), (p) =>
    p ? { ...p, targets: p.targets.map((t) => (t.id === targetId ? { ...t, options: { ...t.options, privacy } as Target['options'] } : t)) } : p,
  );
}

function TargetRow({ post, target, me }: { post: Post; target: Target; me: Me }) {
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const s = TARGET_STATUS[target.status];
  const youtube = target.channel.platform === 'youtube';
  const privacy = (target.options as YouTubeOptions).privacy;
  const time = target.published_at ?? target.scheduled_at ?? post.scheduled_at;

  const afterChange = () => {
    invalidatePosts(post.id);
    void queryClient.invalidateQueries({ queryKey: keys.post(post.id) });
  };
  // Optimistic: the select shows the new value at once; on failure the old value comes back.
  const visibility = useMutation({
    mutationFn: (p: YouTubePrivacy) => hub.setVisibility(post.id, target.id, p),
    onMutate: (next) => {
      const previous = privacy;
      setCachedPrivacy(post.id, target.id, next);
      return { previous };
    },
    onSuccess: () => {
      afterChange();
      toast({ tone: 'success', title: 'Sichtbarkeit auf YouTube geändert' });
    },
    onError: (err, _next, ctx) => {
      if (ctx) setCachedPrivacy(post.id, target.id, ctx.previous);
      fail('Sichtbarkeit konnte nicht geändert werden', err);
    },
  });

  const changePrivacy = async (next: YouTubePrivacy) => {
    if (next === privacy) return;
    if (next === 'public') {
      const ok = await confirm({
        title: 'Video öffentlich schalten?',
        description: `„${post.title || 'Ohne Titel'}“ wird auf ${target.channel.display_name} sofort für alle sichtbar. Abonnenten können eine Benachrichtigung bekommen.`,
        confirmLabel: 'Öffentlich schalten',
      });
      if (!ok) return;
    }
    visibility.mutate(next);
  };
  const retry = useMutation({
    mutationFn: () => hub.retryTarget(post.id, target.id),
    onSuccess: () => {
      afterChange();
      toast({ tone: 'success', title: 'Wird erneut versucht', description: target.channel.display_name });
    },
    onError: (err) => fail('Erneuter Versuch fehlgeschlagen', err),
  });

  return (
    <div className="flex flex-col gap-1.5 border-t border-line px-3.5 py-2.5">
      <div className="flex min-w-0 items-center gap-3">
        <ChannelLabel channel={target.channel} bold className="w-[180px] shrink-0 text-sm" />
        <Badge tone={s.tone}>{s.label}</Badge>
        <span className="text-xs text-muted">
          {target.published_at ? `veröffentlicht ${formatDateTime(target.published_at)}` : time ? `geplant ${formatWhen(time)}` : ''}
        </span>
        <div className="ml-auto flex items-center gap-2">
          {youtube && target.status === 'published' && canOnChannel(me, 'post.visibility', target.channel.id) && (
            <Select
              aria-label="Sichtbarkeit auf YouTube"
              className="h-7 w-[150px]"
              value={privacy}
              disabled={visibility.isPending}
              onChange={(v) => void changePrivacy(v)}
              options={YOUTUBE_PRIVACY}
            />
          )}
          {target.status === 'failed' && canOnChannel(me, 'post.publish', target.channel.id) && (
            <Button onClick={() => retry.mutate()} disabled={retry.isPending}>
              <RotateCcw />
              Erneut versuchen
            </Button>
          )}
          {target.remote_url && (
            <Button variant="link" onClick={() => void openUrl(target.remote_url!)}>
              <ExternalLink />
              Öffnen
            </Button>
          )}
        </div>
      </div>
      {target.media_id && target.media && (
        <p className="text-xs text-muted" title={target.media.filename}>
          Eigene Fassung für diesen Kanal
          {target.media.width && target.media.height ? ` · ${target.media.width} × ${target.media.height}` : ''}
        </p>
      )}
      {target.error && (
        <p role="alert" className="text-xs text-danger">
          {target.error}
        </p>
      )}
      <FirstCommentStatus target={target} />
      {youtube && target.status === 'scheduled' && time && (
        <p className="text-xs text-muted">YouTube schaltet das private Video um {formatTime(time)} frei.</p>
      )}
    </div>
  );
}

export function PublishSection({ post, me }: { post: Post; me: Me }) {
  return (
    <Card id="sec-publish" aria-labelledby="sec-publish-title">
      <CardHeader
        title={<span id="sec-publish-title">Veröffentlichung</span>}
        meta={post.scheduled_at ? `Termin ${formatDateTime(post.scheduled_at)}` : undefined}
      />
      {post.targets.map((t) => (
        <TargetRow key={t.id} post={post} target={t} me={me} />
      ))}
      {post.targets.length === 0 && <p className="border-t border-line px-3.5 py-3 text-xs text-muted">Keine Kanäle.</p>}
    </Card>
  );
}
