import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { Input, NativeSelect } from '@fanout/ui/components/input';
import { PlatformDot, Segmented } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { useMutation } from '@tanstack/react-query';
import { openUrl } from '@tauri-apps/plugin-opener';
import { ExternalLink, RotateCcw } from 'lucide-react';
import { useEffect, useId, useState, type ReactNode } from 'react';
import { FieldHead } from '../../components/ui';
import { TARGET_STATUS, YOUTUBE_PRIVACY } from '../../lib/constants';
import { formatDateTime, formatTime, formatWhen, fromLocalInputs, timeZoneName, toLocalInputs, toRfc3339 } from '../../lib/format';
import { hub, type Me, type Post, type Target, type YouTubeOptions, type YouTubePrivacy } from '../../lib/hub';
import { canOnChannel } from '../../lib/permissions';
import { invalidatePosts, keys, queryClient } from '../../lib/query';
import { useToast } from '../../lib/toast';
import { enabledTargets, type Draft, type ScheduleMode, type TargetDraft } from './draft';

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
    // Follow external changes (reset, reload) without clobbering a half-typed value.
    if (fromLocalInputs(local.date, local.time) !== value && value !== null) setLocal(toLocalInputs(value));
  }, [value]);

  const change = (next: { date: string; time: string }) => {
    setLocal(next);
    onChange(fromLocalInputs(next.date, next.time));
  };

  return (
    <>
      <div className="flex min-w-0 flex-col gap-1.5">
        {!compact && <FieldHead label="Datum" htmlFor={ids.date} />}
        <div>
          <Input
            id={ids.date}
            type="date"
            aria-label={compact ? `Datum ${label ?? ''}` : undefined}
            value={local.date}
            disabled={disabled}
            onChange={(e) => change({ ...local, date: e.target.value })}
          />
        </div>
      </div>
      <div className="flex min-w-0 flex-col gap-1.5">
        {!compact && <FieldHead label="Uhrzeit" htmlFor={ids.time} />}
        <div>
          <Input
            id={ids.time}
            type="time"
            aria-label={compact ? `Uhrzeit ${label ?? ''}` : undefined}
            value={local.time}
            disabled={disabled}
            onChange={(e) => change({ ...local, time: e.target.value })}
          />
        </div>
      </div>
    </>
  );
}

function explanation(draft: Draft, t: TargetDraft): { text: ReactNode; key: string } {
  const at = draft.mode === 'shared' ? draft.sharedAt : draft.mode === 'per_channel' ? t.scheduledAt : null;
  const when = at ? <b>{formatWhen(at)}</b> : null;
  if (t.channel.platform === 'youtube') {
    return draft.mode === 'now'
      ? { text: 'Hub lädt sofort hoch und veröffentlicht direkt.', key: 'videos.insert' }
      : { text: <>Beim Planen sofort als privat hochgeladen · YouTube schaltet {when ?? 'zum Termin'} frei</>, key: 'status.publishAt' };
  }
  if (t.channel.platform === 'tiktok') {
    return draft.mode === 'now'
      ? { text: 'Hub lädt sofort hoch und postet.', key: 'Hub-Scheduler' }
      : { text: <>Hub lädt hoch und postet {when ?? 'zum Termin'}</>, key: 'Hub-Scheduler' };
  }
  return draft.mode === 'now'
    ? { text: 'Hub bereitet den Container vor und veröffentlicht sofort.', key: 'Hub-Scheduler' }
    : { text: <>Hub bereitet den Container vorher vor, veröffentlicht {when ?? 'zum Termin'}</>, key: 'Hub-Scheduler' };
}

export function ScheduleSection({ draft, update, readOnly }: { draft: Draft; update: (fn: (d: Draft) => Draft) => void; readOnly: boolean }) {
  const targets = enabledTargets(draft);
  const tz = timeZoneName();
  const tzId = useId();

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
              <FieldHead label="Zeitzone" htmlFor={tzId} />
              <Input id={tzId} readOnly value={tz} className="font-mono text-muted" />
            </div>
          </div>
        )}
        {draft.mode === 'per_channel' && (
          <div className="flex flex-col gap-2">
            <span className="text-xs text-muted">Zeiten in {tz}</span>
            {targets.map((t) => (
              <div key={t.channel.id} className="grid grid-cols-[180px_minmax(0,1fr)_minmax(0,1fr)] items-center gap-3">
                <PlatformDot platform={t.channel.platform} label={t.channel.display_name} className="min-w-0 truncate text-[13px] font-semibold" />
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
        {targets.length > 0 && (
          <div className="overflow-hidden rounded-[5px] border border-line">
            {targets.map((t, i) => {
              const e = explanation(draft, t);
              return (
                <div key={t.channel.id} className={cn('flex min-w-0 items-center gap-3 px-3.5 py-2.5', i > 0 && 'border-t border-line')}>
                  <PlatformDot platform={t.channel.platform} className="w-[110px] shrink-0 font-semibold" />
                  <span className="min-w-0 flex-1 text-xs [&_b]:font-semibold">{e.text}</span>
                  <span className="font-mono text-[11px] text-muted">{e.key}</span>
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

function TargetRow({ post, target, me }: { post: Post; target: Target; me: Me }) {
  const { toast, fail } = useToast();
  const s = TARGET_STATUS[target.status];
  const youtube = target.channel.platform === 'youtube';
  const privacy = (target.options as YouTubeOptions).privacy;
  const time = target.published_at ?? target.scheduled_at ?? post.scheduled_at;

  const afterChange = () => {
    invalidatePosts(post.id);
    void queryClient.invalidateQueries({ queryKey: keys.post(post.id) });
  };
  const visibility = useMutation({
    mutationFn: (p: YouTubePrivacy) => hub.setVisibility(post.id, target.id, p),
    onSuccess: () => {
      afterChange();
      toast({ tone: 'success', title: 'Sichtbarkeit auf YouTube geändert' });
    },
    onError: (err) => fail('Sichtbarkeit konnte nicht geändert werden', err),
  });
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
        <PlatformDot platform={target.channel.platform} label={target.channel.display_name} className="w-[180px] min-w-0 shrink-0 truncate font-semibold" />
        <Badge tone={s.tone}>{s.label}</Badge>
        <span className="text-xs text-muted">
          {target.published_at ? `veröffentlicht ${formatDateTime(target.published_at)}` : time ? `geplant ${formatWhen(time)}` : ''}
        </span>
        <div className="ml-auto flex items-center gap-2">
          {youtube && target.status === 'published' && canOnChannel(me, 'post.visibility', target.channel.id) && (
            <NativeSelect
              aria-label="Sichtbarkeit auf YouTube"
              className="h-7 w-[150px]"
              value={privacy}
              disabled={visibility.isPending}
              onChange={(e) => visibility.mutate(e.target.value as YouTubePrivacy)}
            >
              {YOUTUBE_PRIVACY.map((p) => (
                <option key={p.value} value={p.value}>
                  {p.label}
                </option>
              ))}
            </NativeSelect>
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
      {target.error && (
        <p role="alert" className="text-xs text-danger">
          {target.error}
        </p>
      )}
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
