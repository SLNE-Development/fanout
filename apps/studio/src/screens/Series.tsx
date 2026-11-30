/**
 * "Serien": recurring formats with name, colour, channels, rhythm, time, text template and checklist, plus the
 * upcoming and missed episodes of the selected series (missing ones can be created from the template).
 */
import { formatDateTime, plural } from '@fanout/ui/format';
import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { ToggleChip } from '@fanout/ui/components/chip';
import { useConfirm } from '@fanout/ui/components/confirm';
import { DatePicker, TimePicker } from '@fanout/ui/components/date-time';
import { Field, Input, Textarea } from '@fanout/ui/components/input';
import { SectionLabel, Segmented } from '@fanout/ui/components/misc';
import { Select } from '@fanout/ui/components/select';
import { EmptyState, ErrorState, InlineError, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { useNavigationGuard } from '@fanout/ui/navigation-guard';
import { useQuery } from '@tanstack/react-query';
import { CalendarPlus, Plus, Repeat, Save, Trash2 } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { Main, Sidebar } from '../components/Shell';
import { ChannelLabel, NavRow, PanelHeader, StatusBadge, SwitchField } from '../components/ui';
import { isoDate } from '../lib/format';
import { hub } from '../lib/hub';
import { cadenceLabel, planning, planningKeys, WEEKDAY_SHORT, type Cadence, type Series as SeriesT, type SeriesInput, type Slot } from '../lib/hub/planning';
import { canAnywhere, canOnAll, canOnChannel } from '../lib/permissions';
import { useCreatePlannedPost } from '../lib/plannedPost';
import { keys, queryClient } from '../lib/query';
import { LEAVE_MESSAGE, useRouter } from '../lib/router';
import { useSession } from '../lib/session';

const COLORS = ['#e5484d', '#f76b15', '#ffc53d', '#30a46c', '#12a594', '#0090ff', '#6e56cf', '#d6409f'];
const NO_TEMPLATE = '__none__';

type Form = {
  name: string;
  description: string;
  color: string | null;
  channelIds: string[];
  kind: Cadence['kind'];
  weekdays: number[];
  everyWeeks: number;
  everyDays: number;
  start: string;
  time: string;
  templateId: string | null;
  checklist: string;
  active: boolean;
};

function emptyForm(): Form {
  return { name: '', description: '', color: COLORS[5]!, channelIds: [], kind: 'weekly', weekdays: [2], everyWeeks: 1, everyDays: 7, start: isoDate(new Date()), time: '18:00', templateId: null, checklist: '', active: true };
}

function toForm(s: SeriesT): Form {
  const c = s.cadence;
  return {
    name: s.name,
    description: s.description,
    color: s.color,
    channelIds: s.channels.map((x) => x.id),
    kind: c.kind,
    weekdays: c.kind === 'weekly' ? c.weekdays : [1],
    everyWeeks: c.kind === 'weekly' ? (c.every_weeks ?? 1) : 1,
    everyDays: c.kind === 'interval' ? c.every_days : 7,
    start: c.start ?? isoDate(new Date()),
    time: c.time,
    templateId: s.template_id,
    checklist: s.checklist.map((x) => x.label).join('\n'),
    active: s.active,
  };
}

function toInput(f: Form): SeriesInput {
  const cadence: Cadence =
    f.kind === 'weekly'
      ? { kind: 'weekly', weekdays: [...f.weekdays].sort(), time: f.time, ...(f.everyWeeks > 1 ? { every_weeks: f.everyWeeks, start: f.start } : {}) }
      : { kind: 'interval', every_days: f.everyDays, start: f.start, time: f.time };
  return {
    name: f.name.trim(),
    description: f.description,
    color: f.color,
    channel_ids: f.channelIds,
    cadence,
    template_id: f.templateId,
    checklist: f.checklist
      .split('\n')
      .map((l) => l.trim())
      .filter(Boolean),
    active: f.active,
  };
}

const SLOT_TONE = { filled: 'success', missing: 'danger', open: 'muted' } as const;
const SLOT_LABEL = { filled: 'geplant', missing: 'fehlt', open: 'offen' } as const;

function Slots({ series, canCreate }: { series: SeriesT; canCreate: boolean }) {
  const from = new Date();
  from.setDate(from.getDate() - 14);
  const to = new Date();
  to.setDate(to.getDate() + 42);
  const range = { from: isoDate(from), to: isoDate(to) };
  const slots = useQuery({ queryKey: planningKeys.seriesSlots(series.id, range.from, range.to), queryFn: () => planning.seriesSlots(series.id, range.from, range.to) });
  const { navigate } = useRouter();
  const planned = useCreatePlannedPost();
  const [busy, setBusy] = useState<string | null>(null);

  const create = async (slot: Slot) => {
    setBusy(slot.at);
    await planned.fromSlot(series, slot, slots.data?.slots);
    setBusy(null);
  };

  return (
    <Card>
      <CardHeader title="Folgen" meta="zwei Wochen zurück, sechs Wochen voraus" />
      {slots.isPending ? (
        <LoadingState />
      ) : slots.isError ? (
        <ErrorState error={slots.error} onRetry={() => void slots.refetch()} />
      ) : (
        <>
          {slots.data.slots.length === 0 && <p className="border-t border-line px-3.5 py-3 text-xs text-muted">Keine Termine in diesem Zeitraum.</p>}
          {slots.data.slots.map((s) => (
            <div key={s.at} className="flex min-w-0 items-center gap-3 border-t border-line px-3.5 py-2">
              <span className="w-[150px] shrink-0 font-mono text-xs">{formatDateTime(s.at)}</span>
              <Badge tone={SLOT_TONE[s.status]}>{SLOT_LABEL[s.status]}</Badge>
              {s.post ? (
                <button type="button" className="flex min-w-0 cursor-pointer items-center gap-2 border-0 bg-transparent p-0 text-left text-sm text-text hover:underline" onClick={() => void navigate({ name: 'composer', postId: s.post!.id })}>
                  <span className="truncate">{s.post.title || 'Ohne Titel'}</span>
                  {s.post.episode && <span className="text-xs text-muted">Folge {s.post.episode}</span>}
                  <StatusBadge status={s.post.status} />
                </button>
              ) : (
                canCreate && (
                  <Button size="sm" className="ml-auto" onClick={() => void create(s)} disabled={busy !== null}>
                    {busy === s.at ? <Spinner /> : <CalendarPlus />}
                    Folge anlegen
                  </Button>
                )
              )}
            </div>
          ))}
          {slots.data.unassigned.length > 0 && (
            <div className="border-t border-line px-3.5 py-2.5 text-xs text-muted">
              Ohne passenden Termin: {slots.data.unassigned.map((p) => p.title || 'Ohne Titel').join(', ')}
            </div>
          )}
        </>
      )}
    </Card>
  );
}

function Editor({ series, onSaved, onDeleted }: { series: SeriesT | null; onSaved: (s: SeriesT) => void; onDeleted: () => void }) {
  const { me } = useSession();
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const initial = useMemo(() => (series ? toForm(series) : emptyForm()), [series]);
  const [form, setForm] = useState<Form>(initial);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<unknown>(null);
  useEffect(() => setForm(initial), [initial]);
  const dirty = JSON.stringify(form) !== JSON.stringify(initial);
  useNavigationGuard(dirty, LEAVE_MESSAGE);

  const channels = useQuery({ queryKey: keys.channels, queryFn: hub.channels });
  const templates = useQuery({ queryKey: keys.templates, queryFn: hub.templates });
  // The Hub needs planning.manage on every channel of an existing series (anywhere for a new one or one without channels).
  const canWrite = series ? canOnAll(me, 'planning.manage', series.channels.map((c) => c.id)) : canAnywhere(me, 'planning.manage');
  const set = (patch: Partial<Form>) => setForm((f) => ({ ...f, ...patch }));
  const valid = form.name.trim() && /^\d\d:\d\d$/.test(form.time) && (form.kind === 'interval' || form.weekdays.length > 0);

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      const input = toInput(form);
      const saved = series ? await planning.updateSeries(series.id, input) : await planning.createSeries(input);
      void queryClient.invalidateQueries({ queryKey: planningKeys.series });
      toast({ tone: 'success', title: series ? 'Serie gespeichert' : 'Serie angelegt', description: saved.name });
      onSaved(saved);
    } catch (err) {
      setError(err);
    } finally {
      setSaving(false);
    }
  };

  const remove = () =>
    series &&
    void confirm({
      title: 'Serie löschen?',
      description: `„${series.name}“ wird gelöscht. ${plural(series.post_count, 'Post bleibt', 'Posts bleiben')} erhalten und verlieren nur die Zuordnung.`,
      confirmLabel: 'Löschen',
      danger: true,
      onConfirm: async () => {
        await planning.deleteSeries(series.id);
        void queryClient.invalidateQueries({ queryKey: planningKeys.series });
        onDeleted();
      },
    }).catch((err) => fail('Löschen fehlgeschlagen', err));

  const toggleChannel = (id: string) => set({ channelIds: form.channelIds.includes(id) ? form.channelIds.filter((x) => x !== id) : [...form.channelIds, id] });
  const toggleDay = (d: number) => set({ weekdays: form.weekdays.includes(d) ? form.weekdays.filter((x) => x !== d) : [...form.weekdays, d] });

  return (
    <div className="flex flex-col gap-4">
      <Card>
        <CardHeader
          title={series ? series.name : 'Neue Serie'}
          meta={series ? `${cadenceLabel(series.cadence)} · ${plural(series.post_count, 'Post', 'Posts')}` : undefined}
          actions={
            canWrite && (
              <>
                {series && (
                  <Button variant="danger" onClick={remove}>
                    <Trash2 />
                    Löschen
                  </Button>
                )}
                <Button variant="primary" disabled={!valid || saving || (!dirty && !!series)} onClick={() => void save()}>
                  {saving ? <Spinner /> : <Save />}
                  {series ? 'Speichern' : 'Anlegen'}
                </Button>
              </>
            )
          }
        />
        <CardBody className="flex flex-col gap-4">
          <div className="grid grid-cols-[minmax(0,1fr)_auto] gap-4">
            <Field label="Name" htmlFor="series-name">
              <Input id="series-name" value={form.name} maxLength={120} readOnly={!canWrite} onChange={(e) => set({ name: e.target.value })} placeholder="z. B. Tipp der Woche" />
            </Field>
            <div className="flex flex-col gap-1.5">
              <span className="text-ui font-semibold">Farbe</span>
              <div className="flex gap-1" role="radiogroup" aria-label="Farbe der Serie">
                {COLORS.map((c) => (
                  <button
                    key={c}
                    type="button"
                    role="radio"
                    aria-checked={form.color === c}
                    aria-label={`Farbe ${c}`}
                    disabled={!canWrite}
                    onClick={() => set({ color: c })}
                    className="size-6 cursor-pointer rounded-full border-2 border-transparent aria-checked:border-text"
                    style={{ background: c }}
                  />
                ))}
              </div>
            </div>
          </div>
          <Field label="Beschreibung" htmlFor="series-desc">
            <Textarea id="series-desc" rows={2} value={form.description} readOnly={!canWrite} onChange={(e) => set({ description: e.target.value })} />
          </Field>
          <div className="flex flex-col gap-1.5">
            <span className="text-ui font-semibold">Kanäle</span>
            <div className="flex flex-wrap gap-1.5">
              {(channels.data ?? []).map((c) => (
                <ToggleChip key={c.id} pressed={form.channelIds.includes(c.id)} disabled={!canWrite || !canOnChannel(me, 'planning.manage', c.id)} onClick={() => toggleChannel(c.id)}>
                  <ChannelLabel channel={c} />
                </ToggleChip>
              ))}
            </div>
          </div>
          <div className="flex flex-col gap-2">
            <div className="flex items-center gap-3">
              <span className="text-ui font-semibold">Rhythmus</span>
              <Segmented
                name="series-kind"
                label="Rhythmus"
                value={form.kind}
                onChange={(kind) => canWrite && set({ kind })}
                options={[
                  { value: 'weekly', label: 'An Wochentagen' },
                  { value: 'interval', label: 'Alle paar Tage' },
                ]}
              />
            </div>
            {form.kind === 'weekly' ? (
              <div className="flex flex-wrap items-center gap-3">
                <div className="flex gap-1">
                  {WEEKDAY_SHORT.map((d, i) => (
                    <ToggleChip key={d} pressed={form.weekdays.includes(i + 1)} disabled={!canWrite} onClick={() => toggleDay(i + 1)}>
                      {d}
                    </ToggleChip>
                  ))}
                </div>
                <label className="flex items-center gap-2 text-sm">
                  alle
                  <Input type="number" min={1} max={52} className="w-16" value={form.everyWeeks} readOnly={!canWrite} onChange={(e) => set({ everyWeeks: Math.min(52, Math.max(1, Number(e.target.value) || 1)) })} />
                  Woche(n)
                </label>
              </div>
            ) : (
              <label className="flex items-center gap-2 text-sm">
                alle
                <Input type="number" min={1} max={365} className="w-20" value={form.everyDays} readOnly={!canWrite} onChange={(e) => set({ everyDays: Math.min(365, Math.max(1, Number(e.target.value) || 1)) })} />
                Tage
              </label>
            )}
            <div className="grid grid-cols-3 gap-3">
              <Field label="Uhrzeit" htmlFor="series-time" help="deutsche Zeit">
                <TimePicker id="series-time" value={form.time} readOnly={!canWrite} onChange={(time) => set({ time })} />
              </Field>
              {(form.kind === 'interval' || form.everyWeeks > 1) && (
                <Field label="Ab" htmlFor="series-start">
                  <DatePicker id="series-start" value={form.start} readOnly={!canWrite} onChange={(start) => set({ start })} />
                </Field>
              )}
            </div>
          </div>
          <Field label="Text-Vorlage" htmlFor="series-template" help="Neue Folgen starten mit diesem Text.">
            <Select
              id="series-template"
              value={form.templateId ?? NO_TEMPLATE}
              readOnly={!canWrite}
              onChange={(v) => set({ templateId: v === NO_TEMPLATE ? null : v })}
              options={[{ value: NO_TEMPLATE, label: 'Keine Vorlage' }, ...(templates.data ?? []).filter((t) => t.kind === 'text').map((t) => ({ value: t.id, label: t.name }))]}
            />
          </Field>
          <Field label="Checkliste" htmlFor="series-checklist" help="Ein Punkt pro Zeile, z. B. „Thumbnail mit Logo“. Erscheint bei jeder Folge im Post.">
            <Textarea id="series-checklist" rows={4} value={form.checklist} readOnly={!canWrite} onChange={(e) => set({ checklist: e.target.value })} />
          </Field>
          <SwitchField label="Aktiv – Termine im Kalender zeigen" checked={form.active} disabled={!canWrite} onChange={(active) => set({ active })} />
          <InlineError error={error} />
        </CardBody>
      </Card>
      {series && <Slots series={series} canCreate={canAnywhere(me, 'post.create')} />}
    </div>
  );
}

export function Series() {
  const { me } = useSession();
  const series = useQuery({ queryKey: planningKeys.series, queryFn: () => planning.series() });
  const [selected, setSelected] = useState<string | 'new' | null>(null);
  const list = series.data ?? [];
  const current = selected === 'new' ? null : (list.find((s) => s.id === selected) ?? list[0] ?? null);
  const creating = selected === 'new' || (series.data && list.length === 0);
  const canWrite = canAnywhere(me, 'planning.manage');

  return (
    <>
      <Sidebar collapseKey="series" label="Serien">
        <PanelHeader
          title="Serien"
          actions={
            canWrite && (
              <Button size="icon-sm" variant="ghost" aria-label="Neue Serie" onClick={() => setSelected('new')}>
                <Plus />
              </Button>
            )
          }
        />
        <div className="flex flex-col gap-0.5 px-2 pb-3">
          {series.isPending && <p className="px-2 text-xs text-muted">Lädt…</p>}
          {list.map((s) => (
            <NavRow key={s.id} active={!creating && current?.id === s.id} count={s.post_count} onClick={() => setSelected(s.id)}>
              <span aria-hidden="true" className="size-2.5 shrink-0 rounded-full" style={{ background: s.color ?? 'var(--muted)' }} />
              <span className="truncate">{s.name}</span>
              {!s.active && <span className="text-micro text-muted">pausiert</span>}
            </NavRow>
          ))}
        </div>
        <SectionLabel>So funktioniert es</SectionLabel>
        <p className="px-3 pb-4 text-xs text-muted">
          Eine Serie beschreibt ein wiederkehrendes Format. Der Kalender zeigt ihre Termine und markiert, welche Folgen noch fehlen – ein Klick legt die Folge mit Vorlage an.
        </p>
      </Sidebar>
      <Main label="Serien" className="flex flex-col gap-4">
        <h1 className="text-xl font-semibold">Serien & wiederkehrende Formate</h1>
        {series.isError && !series.data ? (
          <ErrorState error={series.error} onRetry={() => void series.refetch()} title="Serien konnten nicht geladen werden" />
        ) : series.isPending ? (
          <LoadingState />
        ) : creating ? (
          canWrite ? (
            <Editor key="new" series={null} onSaved={(s) => setSelected(s.id)} onDeleted={() => setSelected(null)} />
          ) : (
            <EmptyState icon={<Repeat />} title="Noch keine Serien" description="Serien legt an, wer Planung verwalten darf." />
          )
        ) : current ? (
          <Editor key={current.id} series={current} onSaved={(s) => setSelected(s.id)} onDeleted={() => setSelected(null)} />
        ) : null}
      </Main>
    </>
  );
}
