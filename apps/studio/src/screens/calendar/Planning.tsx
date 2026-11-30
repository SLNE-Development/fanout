/**
 * Planning layers of the calendar week: an all-day lane with public holidays, the team's occasions (events,
 * campaigns, reminders) and the expected episodes of series (planned vs. missing), plus an optional overlay of
 * good posting hours for one channel.
 */
import { Button } from '@fanout/ui/components/button';
import { useConfirm } from '@fanout/ui/components/confirm';
import { DatePicker } from '@fanout/ui/components/date-time';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Input, Textarea } from '@fanout/ui/components/input';
import { SectionLabel } from '@fanout/ui/components/misc';
import { Select } from '@fanout/ui/components/select';
import { InlineError, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { useMutation, useQueries, useQuery } from '@tanstack/react-query';
import { CalendarPlus, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { ChannelLabel, SwitchField } from '../../components/ui';
import { isoDate } from '../../lib/format';
import type { Channel } from '../../lib/hub';
import {
  CONFIDENCE_LABEL,
  EVENT_KIND_LABEL,
  planning,
  planningKeys,
  type BestTimes,
  type CalendarEvent,
  type CalendarEventKind,
  type Holiday,
  type Series,
  type Slot,
} from '../../lib/hub/planning';
import { canAnywhere, canOnChannel } from '../../lib/permissions';
import { useCreatePlannedPost } from '../../lib/plannedPost';
import { queryClient } from '../../lib/query';
import { useRouter } from '../../lib/router';
import { useSession } from '../../lib/session';

const NO_CHANNEL = '__none__';
const OFF = '__off__';

function addDays(d: Date, n: number): Date {
  const x = new Date(d);
  x.setDate(x.getDate() + n);
  return x;
}

// ---------------------------------------------------------------------------------------------------------
// Data
// ---------------------------------------------------------------------------------------------------------

export type PlanningOptions = { holidays: boolean; heatChannelId: string | null };

export function usePlanningOptions() {
  const [options, setOptions] = useState<PlanningOptions>(() => {
    try {
      return { holidays: localStorage.getItem('fanout.calendar.holidays') !== 'false', heatChannelId: null };
    } catch {
      return { holidays: true, heatChannelId: null };
    }
  });
  const set = (patch: Partial<PlanningOptions>) =>
    setOptions((o) => {
      const next = { ...o, ...patch };
      try {
        localStorage.setItem('fanout.calendar.holidays', String(next.holidays));
      } catch {
        // Preference only.
      }
      return next;
    });
  return [options, set] as const;
}

export type SeriesSlots = { series: Series; slots: Slot[] };

export function useWeekPlanning(weekStart: Date, options: PlanningOptions) {
  const from = isoDate(weekStart);
  const to = isoDate(addDays(weekStart, 6));
  const calendar = useQuery({
    queryKey: planningKeys.calendar({ from, to, holidays: options.holidays }),
    queryFn: () => planning.calendar({ from, to, holidays: options.holidays }),
    retry: false,
  });
  const series = useQuery({ queryKey: planningKeys.series, queryFn: () => planning.series(true), retry: false, staleTime: 60_000 });
  const active = (series.data ?? []).filter((s) => s.active);
  const slots = useQueries({
    queries: active.map((s) => ({
      queryKey: planningKeys.seriesSlots(s.id, from, to),
      queryFn: () => planning.seriesSlots(s.id, from, to),
      retry: false,
    })),
  });
  const heat = useQuery({
    queryKey: planningKeys.bestTimes(options.heatChannelId ?? ''),
    queryFn: () => planning.bestTimes(options.heatChannelId!),
    enabled: !!options.heatChannelId,
    retry: false,
    staleTime: 10 * 60_000,
  });
  const seriesSlots: SeriesSlots[] = active.map((s, i) => ({ series: s, slots: slots[i]?.data?.slots ?? [] }));
  return { events: calendar.data?.events ?? [], holidays: calendar.data?.holidays ?? [], error: calendar.error, seriesSlots, heat: heat.data ?? null, heatError: heat.error };
}

// ---------------------------------------------------------------------------------------------------------
// All-day lane
// ---------------------------------------------------------------------------------------------------------

const EVENT_CLASS: Record<CalendarEventKind, string> = {
  event: 'border-primary/50 bg-accent-soft text-primary',
  campaign: 'border-[color-mix(in_srgb,var(--ig)_50%,transparent)] bg-[color-mix(in_srgb,var(--ig)_12%,transparent)]',
  reminder: 'border-warning/60 bg-[color-mix(in_srgb,var(--warning)_12%,transparent)]',
  holiday: 'border-line bg-surface-raised',
};

function inRange(date: string, e: CalendarEvent) {
  return date >= e.starts_on && date <= (e.ends_on ?? e.starts_on);
}

export function AllDayLane({
  weekStart,
  events,
  holidays,
  seriesSlots,
  onOpenEvent,
  onNewEvent,
}: {
  weekStart: Date;
  events: CalendarEvent[];
  holidays: Holiday[];
  seriesSlots: SeriesSlots[];
  onOpenEvent: (e: CalendarEvent) => void;
  onNewEvent: (date: string) => void;
}) {
  const { me } = useSession();
  const { navigate } = useRouter();
  const planned = useCreatePlannedPost();
  const [busy, setBusy] = useState<string | null>(null);
  const canPlan = canAnywhere(me, 'planning.manage');
  const canCreate = canAnywhere(me, 'post.create');
  const days = Array.from({ length: 7 }, (_, i) => isoDate(addDays(weekStart, i)));
  const hasAny = events.length > 0 || holidays.length > 0 || seriesSlots.some((s) => s.slots.length > 0);
  if (!hasAny && !canPlan) return null;

  const createFromSlot = async (s: SeriesSlots, slot: Slot) => {
    setBusy(slot.at);
    await planned.fromSlot(s.series, slot, s.slots);
    setBusy(null);
  };

  return (
    <div className="grid grid-cols-[52px_repeat(7,minmax(0,1fr))] border-b border-line">
      <div className="pt-1.5 pr-2 text-right text-micro text-muted">ganztags</div>
      {days.map((date) => {
        const dayHolidays = holidays.filter((h) => h.date === date);
        const dayEvents = events.filter((e) => inRange(date, e));
        const daySlots = seriesSlots.flatMap((s) => s.slots.filter((sl) => sl.date === date).map((sl) => ({ s, sl })));
        return (
          <div key={date} className="group/lane flex min-h-[30px] min-w-0 flex-col gap-0.5 border-l border-line p-1">
            {dayHolidays.map((h) => (
              <span
                key={h.name}
                className={cn('truncate rounded-[3px] border px-1.5 py-px text-micro', EVENT_CLASS.holiday, !h.nationwide && 'text-muted')}
                title={`${h.name}${h.nationwide ? ' – bundesweiter Feiertag' : ` – Feiertag in ${h.states.join(', ')}`}${h.note ? ` (${h.note})` : ''}`}
              >
                {h.name}
                {!h.nationwide && ` (${h.states.length > 3 ? `${h.states.length} Länder` : h.states.join(', ')})`}
              </span>
            ))}
            {dayEvents.map((e) => (
              <button
                key={e.id}
                type="button"
                onClick={() => onOpenEvent(e)}
                className={cn('cursor-pointer truncate rounded-[3px] border px-1.5 py-px text-left text-micro font-semibold text-text', EVENT_CLASS[e.kind])}
                title={`${EVENT_KIND_LABEL[e.kind]}: ${e.title}${e.channel ? ` · ${e.channel.display_name}` : ''}${e.reminder_days_before !== null ? ` · Erinnerung ${e.reminder_days_before} Tage vorher` : ''}`}
              >
                {e.title}
              </button>
            ))}
            {daySlots.map(({ s, sl }) => {
              const color = s.series.color ?? 'var(--muted)';
              const filled = sl.status === 'filled' && sl.post;
              const time = new Date(sl.at).toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' });
              return (
                <button
                  key={`${s.series.id}-${sl.at}`}
                  type="button"
                  disabled={!filled && (!canCreate || busy !== null)}
                  onClick={() => (filled ? void navigate({ name: 'composer', postId: sl.post!.id }) : void createFromSlot(s, sl))}
                  className={cn(
                    'flex min-w-0 cursor-pointer items-center gap-1 rounded-[3px] border px-1.5 py-px text-left text-micro text-text disabled:cursor-default',
                    filled ? 'border-solid' : 'border-dashed',
                    sl.status === 'missing' && 'text-danger',
                  )}
                  style={{ borderColor: color, background: filled ? `color-mix(in srgb, ${color} 14%, transparent)` : undefined }}
                  title={
                    filled
                      ? `${s.series.name}: ${sl.post!.title || 'Ohne Titel'} – öffnen`
                      : sl.status === 'missing'
                        ? `${s.series.name}: Folge um ${time} fehlt – klicken legt sie aus der Vorlage an`
                        : `${s.series.name}: Folge um ${time} noch offen – klicken legt sie aus der Vorlage an`
                  }
                >
                  {busy === sl.at ? <Spinner className="size-3" /> : !filled && <Plus aria-hidden="true" className="size-3 shrink-0" />}
                  <span className="truncate">
                    {time} {s.series.name}
                    {filled && sl.post!.episode ? ` #${sl.post!.episode}` : ''}
                    {sl.status === 'missing' && ' fehlt'}
                  </span>
                </button>
              );
            })}
            {canPlan && (
              <button
                type="button"
                aria-label={`Anlass am ${date.split('-').reverse().join('.')} hinzufügen`}
                onClick={() => onNewEvent(date)}
                className="mt-auto hidden h-4 cursor-pointer items-center justify-center rounded-[3px] border-0 bg-transparent text-muted group-hover/lane:flex hover:bg-surface-raised hover:text-text"
              >
                <Plus className="size-3" />
              </button>
            )}
          </div>
        );
      })}
    </div>
  );
}

// ---------------------------------------------------------------------------------------------------------
// Good-hours overlay
// ---------------------------------------------------------------------------------------------------------

/** Shaded hours of one day column: the stronger, the better that hour usually works for the channel. */
export function HeatOverlay({ heat, day, startHour, endHour, hourPx }: { heat: BestTimes; day: number; startHour: number; endHour: number; hourPx: number }) {
  const weekday = day + 1;
  const best = new Set(heat.recommendations.filter((r) => r.weekday === weekday).map((r) => r.hour));
  const buckets = heat.buckets.filter((b) => b.weekday === weekday && b.hour >= startHour && b.hour < endHour);
  const hours = new Map(buckets.map((b) => [b.hour, b]));
  for (const r of heat.recommendations) if (r.weekday === weekday && !hours.has(r.hour)) hours.set(r.hour, { weekday, hour: r.hour, posts: r.posts, score: r.score, confidence: r.confidence });
  return (
    <>
      {[...hours.values()]
        .filter((b) => b.hour >= startHour && b.hour < endHour && (b.score >= 1 || best.has(b.hour)))
        .map((b) => {
          const strength = Math.min(1, Math.max(0.15, (b.score - 0.9) / 0.6));
          return (
            <div
              key={b.hour}
              aria-hidden="true"
              title={`${String(b.hour).padStart(2, '0')}:00 – ${best.has(b.hour) ? 'beste Zeit' : 'gute Zeit'} (${CONFIDENCE_LABEL[b.confidence]})`}
              className={cn('pointer-events-none absolute inset-x-0', best.has(b.hour) && 'border-l-2 border-success')}
              style={{ top: (b.hour - startHour) * hourPx, height: hourPx, background: `color-mix(in srgb, var(--success) ${Math.round(strength * 22)}%, transparent)` }}
            />
          );
        })}
    </>
  );
}

// ---------------------------------------------------------------------------------------------------------
// Sidebar controls
// ---------------------------------------------------------------------------------------------------------

export function PlanningControls({
  options,
  setOptions,
  channels,
  heat,
  heatError,
  onNewEvent,
}: {
  options: PlanningOptions;
  setOptions: (patch: Partial<PlanningOptions>) => void;
  channels: Channel[];
  heat: BestTimes | null;
  heatError: unknown;
  onNewEvent: () => void;
}) {
  const { me } = useSession();
  const usable = channels.filter((c) => canOnChannel(me, 'analytics.view', c.id) && canOnChannel(me, 'post.view', c.id));
  return (
    <>
      <SectionLabel className="mt-1.5">Planung</SectionLabel>
      <div className="flex flex-col gap-2.5 px-3 pb-2">
        <SwitchField label="Feiertage zeigen" checked={options.holidays} onChange={(holidays) => setOptions({ holidays })} />
        {usable.length > 0 && (
          <div className="flex flex-col gap-1">
            <span className="text-xs font-semibold">Gute Zeiten einblenden</span>
            <Select
              aria-label="Gute Zeiten für Kanal"
              value={options.heatChannelId ?? OFF}
              onChange={(v) => setOptions({ heatChannelId: v === OFF ? null : v })}
              options={[{ value: OFF, label: 'Aus' }, ...usable.map((c) => ({ value: c.id, label: <ChannelLabel channel={c} /> }))]}
            />
            {heat && <span className="text-micro text-muted">{heat.note}</span>}
            {!!heatError && <InlineError error={heatError} />}
          </div>
        )}
        {canAnywhere(me, 'planning.manage') && (
          <Button size="sm" className="self-start" onClick={onNewEvent}>
            <CalendarPlus />
            Anlass hinzufügen
          </Button>
        )}
      </div>
    </>
  );
}

// ---------------------------------------------------------------------------------------------------------
// Event dialog
// ---------------------------------------------------------------------------------------------------------

export type EventDraft = { event: CalendarEvent | null; date: string };

export function EventDialog({ draft, channels, onClose }: { draft: EventDraft; channels: Channel[]; onClose: () => void }) {
  const { me } = useSession();
  const { toast } = useToast();
  const confirm = useConfirm();
  const e = draft.event;
  const [title, setTitle] = useState(e?.title ?? '');
  const [description, setDescription] = useState(e?.description ?? '');
  const [kind, setKind] = useState<CalendarEventKind>(e?.kind === 'holiday' ? 'event' : (e?.kind ?? 'event'));
  const [startsOn, setStartsOn] = useState(e?.starts_on ?? draft.date);
  const [endsOn, setEndsOn] = useState(e?.ends_on ?? '');
  const [channelId, setChannelId] = useState(e?.channel?.id ?? NO_CHANNEL);
  const [reminder, setReminder] = useState(e?.reminder_days_before === null || e?.reminder_days_before === undefined ? '' : String(e.reminder_days_before));
  const canWrite = e ? (e.channel ? canOnChannel(me, 'planning.manage', e.channel.id) : canAnywhere(me, 'planning.manage')) : canAnywhere(me, 'planning.manage');
  const reminderValue = reminder.trim() === '' ? null : Number(reminder);
  const validReminder = reminderValue === null || (Number.isInteger(reminderValue) && reminderValue >= 0 && reminderValue <= 365);
  const validRange = !endsOn || endsOn >= startsOn;

  const save = useMutation({
    mutationFn: () => {
      const input = {
        title: title.trim(),
        description,
        kind,
        starts_on: startsOn,
        ends_on: endsOn || null,
        channel_id: channelId === NO_CHANNEL ? null : channelId,
        reminder_days_before: reminderValue,
      };
      return e ? planning.updateEvent(e.id, input) : planning.createEvent(input);
    },
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: planningKeys.allCalendar });
      toast({ tone: 'success', title: e ? 'Anlass gespeichert' : 'Anlass angelegt' });
      onClose();
    },
  });

  const remove = () =>
    e &&
    void confirm({
      title: 'Anlass löschen?',
      description: `„${e.title}“ wird aus dem Kalender gelöscht.`,
      confirmLabel: 'Löschen',
      danger: true,
      onConfirm: async () => {
        await planning.deleteEvent(e.id);
        void queryClient.invalidateQueries({ queryKey: planningKeys.allCalendar });
        onClose();
      },
    });

  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={e ? (canWrite ? 'Anlass bearbeiten' : e.title) : 'Neuer Anlass'}
      description="Ereignisse, Kampagnen und Erinnerungen erscheinen in der Ganztags-Zeile des Kalenders."
      footer={
        <>
          {e && canWrite && (
            <Button variant="danger" className="mr-auto" onClick={remove}>
              <Trash2 />
              Löschen
            </Button>
          )}
          <Button onClick={onClose}>{canWrite ? 'Abbrechen' : 'Schließen'}</Button>
          {canWrite && (
            <Button variant="primary" disabled={!title.trim() || !startsOn || !validRange || !validReminder || save.isPending} onClick={() => save.mutate()}>
              {save.isPending && <Spinner />}
              Speichern
            </Button>
          )}
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field label="Titel" htmlFor="ev-title">
          <Input id="ev-title" value={title} maxLength={200} readOnly={!canWrite} onChange={(x) => setTitle(x.target.value)} placeholder="z. B. Black Friday" />
        </Field>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Art" htmlFor="ev-kind">
            <Select
              id="ev-kind"
              value={kind}
              readOnly={!canWrite}
              onChange={setKind}
              options={(['event', 'campaign', 'reminder'] as CalendarEventKind[]).map((k) => ({ value: k, label: EVENT_KIND_LABEL[k] }))}
            />
          </Field>
          <Field label="Kanal (optional)" htmlFor="ev-channel">
            <Select
              id="ev-channel"
              value={channelId}
              readOnly={!canWrite}
              onChange={setChannelId}
              options={[{ value: NO_CHANNEL, label: 'Alle Kanäle' }, ...channels.filter((c) => canOnChannel(me, 'planning.manage', c.id)).map((c) => ({ value: c.id, label: <ChannelLabel channel={c} /> }))]}
            />
          </Field>
          <Field label="Von" htmlFor="ev-start">
            <DatePicker id="ev-start" value={startsOn} readOnly={!canWrite} onChange={setStartsOn} />
          </Field>
          <Field label="Bis (optional)" htmlFor="ev-end" error={validRange ? undefined : 'Das Ende liegt vor dem Anfang.'}>
            <DatePicker id="ev-end" value={endsOn} min={startsOn} readOnly={!canWrite} onChange={setEndsOn} />
          </Field>
        </div>
        <Field
          label="Erinnerung (Tage vorher, optional)"
          htmlFor="ev-reminder"
          help="Das Team bekommt dann eine Nachricht in Discord oder Slack, falls eingerichtet."
          error={validReminder ? undefined : 'Bitte eine Zahl von 0 bis 365.'}
        >
          <Input id="ev-reminder" type="number" min={0} max={365} className="w-28" value={reminder} readOnly={!canWrite} onChange={(x) => setReminder(x.target.value)} />
        </Field>
        <Field label="Notiz" htmlFor="ev-desc">
          <Textarea id="ev-desc" rows={3} value={description} readOnly={!canWrite} onChange={(x) => setDescription(x.target.value)} />
        </Field>
        <InlineError error={save.error} />
      </div>
    </Dialog>
  );
}
