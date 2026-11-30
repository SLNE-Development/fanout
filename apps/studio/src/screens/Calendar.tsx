import { formatTime } from '@fanout/ui/format';
import { ErrorState, Spinner } from '@fanout/ui/components/state';
import { Button } from '@fanout/ui/components/button';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { DatePicker, MonthGrid, parseIsoDate, TimePicker } from '@fanout/ui/components/date-time';
import { Dialog } from '@fanout/ui/components/dialog';
import { Label } from '@fanout/ui/components/input';
import { PLATFORM_LABEL, SectionLabel } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { popupSurface } from '@fanout/ui/components/select';
import { Popover } from '@base-ui/react/popover';
import { useQuery } from '@tanstack/react-query';
import { CalendarClock, ChevronLeft, ChevronRight, Ellipsis, ExternalLink } from 'lucide-react';
import { useEffect, useId, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import { ActionMenu, type MenuAction } from '@fanout/ui/components/action-menu';
import { PostThumb } from '../components/PostThumb';
import { Main, Sidebar } from '../components/Shell';
import { ChannelLabel, PlatformIcon } from '../components/ui';
import { useConfirm } from '@fanout/ui/components/confirm';
import { PLATFORM_ABBR, POST_STATUS } from '../lib/constants';
import { formatWhen, isoDate, sameDay, toLocalInputs, toRfc3339 } from '../lib/format';
import { hub, type Platform, type Post } from '../lib/hub';
import { canEditPost, canOnAll } from '../lib/permissions';
import { effectiveTime, isEditableStatus, isFailed, postPlatforms } from '../lib/posts';
import { invalidatePosts, keys } from '../lib/query';
import { useRouter } from '../lib/router';
import { useSession } from '../lib/session';
import { useToast } from '@fanout/ui/components/toast';
import { AllDayLane, EventDialog, HeatOverlay, PlanningControls, usePlanningOptions, useWeekPlanning, type EventDraft } from './calendar/Planning';

const START_HOUR = 8;
const END_HOUR = 22;
const HOUR_PX = 44;
const EVENT_PX = 58;
const SNAP_MIN = 15;
const DAY_MS = 86_400_000;

const dayFmt = new Intl.DateTimeFormat('de-DE', { weekday: 'long', day: 'numeric', month: 'long' });
const WEEKDAYS = ['Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa', 'So'];
/** Hatching for time that already passed (no drops allowed there). */
const PAST_BACKGROUND = 'repeating-linear-gradient(135deg, color-mix(in srgb, var(--line) 55%, transparent) 0 1px, transparent 1px 7px)';

function startOfWeek(d: Date): Date {
  const x = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const offset = (x.getDay() + 6) % 7;
  x.setDate(x.getDate() - offset);
  return x;
}

function addDays(d: Date, n: number): Date {
  const x = new Date(d);
  x.setDate(x.getDate() + n);
  return x;
}

/** ISO 8601 week number. */
function isoWeek(d: Date): number {
  const t = new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()));
  const day = t.getUTCDay() || 7;
  t.setUTCDate(t.getUTCDate() + 4 - day);
  const yearStart = new Date(Date.UTC(t.getUTCFullYear(), 0, 1));
  return Math.ceil(((t.getTime() - yearStart.getTime()) / DAY_MS + 1) / 7);
}

function weekTitle(start: Date): string {
  const end = addDays(start, 6);
  const month = new Intl.DateTimeFormat('de-DE', { month: 'long' });
  if (start.getMonth() === end.getMonth()) return `${start.getDate()}.–${end.getDate()}. ${month.format(end)} ${end.getFullYear()}`;
  if (start.getFullYear() === end.getFullYear()) return `${start.getDate()}. ${month.format(start)} – ${end.getDate()}. ${month.format(end)} ${end.getFullYear()}`;
  return `${start.getDate()}. ${month.format(start)} ${start.getFullYear()} – ${end.getDate()}. ${month.format(end)} ${end.getFullYear()}`;
}

type Kind = 'live' | 'plan' | 'err' | 'draft';
function kindOf(post: Post): Kind {
  if (isFailed(post)) return 'err';
  if (post.status === 'published') return 'live';
  if (post.status === 'scheduled' || post.status === 'publishing') return 'plan';
  return 'draft';
}

const KIND_CLASS: Record<Kind, string> = {
  live: 'border border-line bg-surface-raised',
  plan: 'border border-primary bg-accent-soft',
  err: 'border border-danger bg-[color-mix(in_srgb,var(--danger)_10%,transparent)]',
  draft: 'border border-dashed border-line-strong bg-surface',
};

type Placed = { post: Post; day: number; top: number; col: number; cols: number; clamped: 'early' | 'late' | null; hidden?: boolean };
/** Posts of one overlap group that do not fit side by side: a "+N" chip in the second column opens them. */
type Overflow = { key: string; day: number; top: number; posts: Placed[] };

/** At most this many posts side by side; more would be unreadable slivers. */
const MAX_COLS = 2;

/**
 * Positions posts in the week grid; overlapping posts share the column width. When more than `MAX_COLS` overlap,
 * the first column stays and the rest collapse into a "+N" chip in the second column.
 */
export function layout(posts: Post[], weekStart: Date): { placed: Placed[]; overflow: Overflow[] } {
  const overflow: Overflow[] = [];
  const placed: Placed[] = [];
  for (const post of posts) {
    const t = effectiveTime(post);
    if (!t) continue;
    const d = new Date(t);
    let day = -1;
    for (let i = 0; i < 7; i++) if (sameDay(d, addDays(weekStart, i))) day = i;
    if (day < 0) continue;
    const minutes = (d.getHours() - START_HOUR) * 60 + d.getMinutes();
    const max = (END_HOUR - START_HOUR) * HOUR_PX - EVENT_PX;
    const raw = (minutes / 60) * HOUR_PX;
    placed.push({ post, day, top: Math.min(Math.max(raw, 0), max), col: 0, cols: 1, clamped: raw < 0 ? 'early' : raw > max ? 'late' : null });
  }
  for (let day = 0; day < 7; day++) {
    const items = placed.filter((p) => p.day === day).sort((a, b) => a.top - b.top);
    let cluster: Placed[] = [];
    let clusterEnd = -1;
    const flush = () => {
      const cols = Math.max(1, ...cluster.map((c) => c.col + 1));
      if (cols > MAX_COLS) {
        const extra = cluster.filter((c) => c.col > 0);
        extra.forEach((c) => (c.hidden = true));
        cluster.forEach((c) => (c.cols = MAX_COLS));
        overflow.push({ key: `${day}-${extra[0]!.post.id}`, day, top: Math.min(...extra.map((c) => c.top)), posts: extra });
      } else cluster.forEach((c) => (c.cols = cols));
      cluster = [];
    };
    for (const item of items) {
      if (item.top >= clusterEnd) flush();
      const used = cluster.filter((c) => c.top + EVENT_PX > item.top).map((c) => c.col);
      let col = 0;
      while (used.includes(col)) col++;
      item.col = col;
      cluster.push(item);
      clusterEnd = Math.max(clusterEnd, item.top + EVENT_PX);
    }
    flush();
  }
  return { placed, overflow };
}

const platformsText = (post: Post) => postPlatforms(post).map((p: Platform) => PLATFORM_ABBR[p]).join(', ');

type Drag = { post: Post; offsetY: number; x: number; y: number; moved: boolean; startX: number; startY: number };
type MoveDialog = { post: Post; date: string; time: string };

export function Calendar() {
  const { me } = useSession();
  const { route, navigate } = useRouter();
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const routeDate = route.name === 'calendar' ? route.date : undefined;
  const [weekStart, setWeekStart] = useState(() => startOfWeek(parseIsoDate(routeDate) ?? new Date()));
  const [month, setMonth] = useState(() => new Date(weekStart.getFullYear(), weekStart.getMonth(), 1));
  const [hidden, setHidden] = useState<Set<string>>(new Set());
  const [now, setNow] = useState(() => new Date());
  const [drag, setDrag] = useState<Drag | null>(null);
  const [pending, setPending] = useState<string | null>(null);
  const [moveDialog, setMoveDialog] = useState<MoveDialog | null>(null);
  const columns = useRef<(HTMLDivElement | null)[]>([]);
  const suppressClick = useRef(false);
  const ids = { date: useId(), time: useId() };
  const [planOptions, setPlanOptions] = usePlanningOptions();
  const [eventDraft, setEventDraft] = useState<EventDraft | null>(null);
  const plan = useWeekPlanning(weekStart, planOptions);

  // "Kalender: Woche von …" / "Heute" from the command palette.
  useEffect(() => {
    const d = parseIsoDate(routeDate);
    if (d) setWeekStart(startOfWeek(d));
  }, [routeDate]);

  useEffect(() => {
    const t = setInterval(() => setNow(new Date()), 60_000);
    return () => clearInterval(t);
  }, []);

  const weekEnd = addDays(weekStart, 7);
  const week = useQuery({
    queryKey: keys.posts({ from: weekStart.toISOString(), to: weekEnd.toISOString() }),
    queryFn: () => hub.posts({ from: toRfc3339(weekStart), to: toRfc3339(weekEnd) }),
  });
  const gridStart = startOfWeek(month);
  const gridEnd = addDays(gridStart, 42);
  const monthPosts = useQuery({
    queryKey: keys.posts({ from: gridStart.toISOString(), to: gridEnd.toISOString() }),
    queryFn: () => hub.posts({ from: toRfc3339(gridStart), to: toRfc3339(gridEnd) }),
  });
  const all = useQuery({ queryKey: keys.posts({ all: true }), queryFn: () => hub.posts() });
  const channels = useQuery({ queryKey: keys.channels, queryFn: hub.channels });

  const visible = (p: Post) => p.targets.length === 0 || p.targets.some((t) => !hidden.has(t.channel.id));
  // While the previous week is still shown as placeholder its posts would land on no day – show nothing then.
  const weekReady = !week.isPending && !week.isPlaceholderData;
  const { placed, overflow } = useMemo(
    () => (weekReady ? layout((week.data ?? []).filter(visible), weekStart) : { placed: [], overflow: [] }),
    [week.data, weekStart, hidden, weekReady],
  );
  const unscheduled = (all.data ?? []).filter((p) => isEditableStatus(p) && !effectiveTime(p) && visible(p));
  const busyDays = new Set((monthPosts.data ?? []).map((p) => effectiveTime(p)).filter((t): t is string => !!t).map((t) => isoDate(new Date(t))));

  const canMove = (p: Post) => {
    const chs = p.targets.map((t) => t.channel.id);
    // Unschedule returns the post to "approved", so re-scheduling needs only post.publish.
    if (p.status === 'scheduled') return canOnAll(me, 'post.publish', chs);
    return isEditableStatus(p) && canEditPost(me, p);
  };

  const move = async (post: Post, at: Date): Promise<boolean> => {
    if (at.getTime() < Date.now()) {
      toast({ tone: 'error', title: 'Zeitpunkt liegt in der Vergangenheit', description: 'Wähle einen späteren Termin.' });
      return false;
    }
    const prev = effectiveTime(post);
    if (prev && Math.abs(new Date(prev).getTime() - at.getTime()) < 60_000) return true;
    if (post.status === 'approved') {
      const ok = await confirm({
        title: 'Freigegebenen Post verschieben?',
        description: 'Eine Änderung setzt den Post auf „Entwurf“ zurück; danach ist eine neue Freigabe nötig.',
        confirmLabel: 'Verschieben',
      });
      if (!ok) return false;
    }
    setPending(post.id);
    const iso = toRfc3339(at);
    try {
      if (post.status === 'scheduled') {
        await hub.unschedulePost(post.id);
        try {
          await hub.schedulePost(post.id, iso);
        } catch (err) {
          // Put the original schedule back so the post does not silently stay unscheduled.
          if (prev) await hub.schedulePost(post.id, prev).catch(() => undefined);
          throw err;
        }
      } else {
        await hub.updatePost(post.id, { scheduled_at: iso });
      }
      toast({ tone: 'success', title: 'Termin verschoben', description: `${post.title || 'Ohne Titel'} · ${formatWhen(at)}` });
      return true;
    } catch (err) {
      fail('Verschieben fehlgeschlagen', err);
      return false;
    } finally {
      setPending(null);
      invalidatePosts(post.id);
    }
  };

  /** Day column and time under the pointer, snapped to 15 minutes. */
  const dropTarget = (d: Drag): { day: number; minutes: number; at: Date } | null => {
    for (let i = 0; i < 7; i++) {
      const rect = columns.current[i]?.getBoundingClientRect();
      if (!rect || d.x < rect.left || d.x > rect.right || d.y < rect.top - 20 || d.y > rect.bottom + 20) continue;
      const top = d.y - d.offsetY - rect.top;
      const raw = (top / HOUR_PX) * 60;
      const minutes = Math.min(Math.max(Math.round(raw / SNAP_MIN) * SNAP_MIN, 0), (END_HOUR - START_HOUR) * 60 - SNAP_MIN);
      const at = addDays(weekStart, i);
      at.setHours(START_HOUR, minutes, 0, 0);
      return { day: i, minutes, at };
    }
    return null;
  };

  // Window listeners read the latest values through refs so they stay registered for the whole drag.
  const dragRef = useRef<Drag | null>(null);
  dragRef.current = drag;
  const finishRef = useRef<(d: Drag, x: number, y: number) => void>(() => undefined);
  finishRef.current = (d, x, y) => {
    const target = dropTarget({ ...d, x, y });
    if (target) void move(d.post, target.at);
  };
  const dragging = drag !== null;

  useEffect(() => {
    if (!dragging) return;
    const onMove = (e: PointerEvent) =>
      setDrag((d) => (d ? { ...d, x: e.clientX, y: e.clientY, moved: d.moved || Math.hypot(e.clientX - d.startX, e.clientY - d.startY) > 4 } : d));
    const onUp = (e: PointerEvent) => {
      const d = dragRef.current;
      setDrag(null);
      if (!d?.moved) return;
      suppressClick.current = true;
      setTimeout(() => (suppressClick.current = false), 0);
      finishRef.current(d, e.clientX, e.clientY);
    };
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setDrag(null);
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('keydown', onKey);
    };
  }, [dragging]);

  const startDrag = (e: ReactPointerEvent<HTMLElement>, post: Post, offsetY?: number) => {
    if (e.button !== 0 || !canMove(post) || pending) return;
    const rect = e.currentTarget.getBoundingClientRect();
    setDrag({ post, offsetY: offsetY ?? e.clientY - rect.top, x: e.clientX, y: e.clientY, startX: e.clientX, startY: e.clientY, moved: false });
  };

  const open = (post: Post) => {
    if (suppressClick.current) return;
    void navigate({ name: 'composer', postId: post.id });
  };

  /** Keyboard alternative to dragging: a date/time dialog. */
  const openMoveDialog = (post: Post) => {
    const current = effectiveTime(post);
    const fallback = new Date();
    fallback.setHours(fallback.getHours() + 1, 0, 0, 0);
    const local = toLocalInputs(current && new Date(current).getTime() > Date.now() ? current : toRfc3339(fallback));
    setMoveDialog({ post, date: local.date, time: local.time });
  };
  const dialogAt = moveDialog ? (parseIsoDate(moveDialog.date) && /^\d\d:\d\d$/.test(moveDialog.time) ? new Date(`${moveDialog.date}T${moveDialog.time}:00`) : null) : null;
  const dialogPast = !!dialogAt && dialogAt.getTime() < now.getTime();

  const menuFor = (post: Post): MenuAction[] => [
    { label: 'Öffnen', icon: <ExternalLink />, onSelect: () => open(post) },
    ...(canMove(post) ? [{ label: effectiveTime(post) ? 'Verschieben…' : 'Einplanen…', icon: <CalendarClock />, onSelect: () => openMoveDialog(post) }] : []),
  ];

  const ghost = drag?.moved ? dropTarget(drag) : null;
  const ghostPast = !!ghost && ghost.at.getTime() < now.getTime();
  const today = weekStart.getTime() <= now.getTime() && now.getTime() < weekEnd.getTime() ? (now.getDay() + 6) % 7 : -1;
  const nowTop = ((now.getHours() - START_HOUR) * 60 + now.getMinutes()) * (HOUR_PX / 60);
  const hours = Array.from({ length: END_HOUR - START_HOUR }, (_, i) => START_HOUR + i);
  const gridHeight = hours.length * HOUR_PX;
  const pastHeight = (day: number) => {
    const end = addDays(weekStart, day + 1);
    if (end.getTime() <= now.getTime()) return gridHeight;
    if (day === today) return Math.min(Math.max(nowTop, 0), gridHeight);
    return 0;
  };

  const goToDay = (d: Date) => setWeekStart(startOfWeek(d));

  return (
    <>
      <Sidebar collapseKey="calendar" label="Monat, Filter und Entwürfe">
        <div className="px-2.5 pt-3 pb-2">
          <MonthGrid
            key={`${weekStart.getFullYear()}-${weekStart.getMonth()}`}
            value={null}
            initialFocus={weekStart}
            highlighted={(d) => d >= weekStart && d < weekEnd}
            marked={(d) => busyDays.has(isoDate(d))}
            markedLabel="mit Posts"
            onMonthChange={setMonth}
            onSelect={goToDay}
            className="w-full"
          />
        </div>
        <SectionLabel>Kanäle</SectionLabel>
        <div className="flex flex-col gap-2 px-3">
          {channels.isPending && <p className="text-xs text-muted">Lädt…</p>}
          {channels.data?.map((c) => (
            <label key={c.id} className="flex min-w-0 cursor-pointer items-center gap-2 text-xs">
              <Checkbox
                checked={!hidden.has(c.id)}
                onCheckedChange={(v) =>
                  setHidden((s) => {
                    const n = new Set(s);
                    if (v) n.delete(c.id);
                    else n.add(c.id);
                    return n;
                  })
                }
              />
              <ChannelLabel channel={c} />
            </label>
          ))}
          {channels.data?.length === 0 && <p className="text-xs text-muted">Keine Kanäle verbunden.</p>}
        </div>
        <PlanningControls
          options={planOptions}
          setOptions={setPlanOptions}
          channels={channels.data ?? []}
          heat={plan.heat}
          heatError={plan.heatError}
          onNewEvent={() => setEventDraft({ event: null, date: isoDate(weekStart.getTime() <= now.getTime() && now.getTime() < weekEnd.getTime() ? now : weekStart) })}
        />
        <SectionLabel className="mt-1.5">Noch ohne Termin</SectionLabel>
        <div className="flex flex-col gap-1.5 px-2.5 pb-4">
          {all.isPending && <p className="text-xs text-muted">Lädt…</p>}
          {all.isError && !all.data && <p className="text-xs text-danger">Entwürfe konnten nicht geladen werden.</p>}
          {all.data && unscheduled.length === 0 && <p className="text-xs text-muted">Alle Entwürfe haben einen Termin.</p>}
          {unscheduled.map((p) => (
            <div key={p.id} className="group relative">
              <button
                type="button"
                onPointerDown={(e) => startDrag(e, p, EVENT_PX / 2)}
                onClick={() => open(p)}
                className={cn(
                  'flex w-full cursor-pointer items-center gap-2.5 rounded-md border border-line bg-surface-raised py-2 pr-8 pl-2.5 text-left text-text select-none hover:border-line-strong',
                  canMove(p) && 'cursor-grab',
                  drag?.post.id === p.id && drag.moved && 'opacity-50',
                )}
              >
                <PostThumb post={p} className="h-10 w-[26px] shrink-0" showMeta={false} />
                <span className="flex min-w-0 flex-col gap-0.5">
                  <span className="truncate text-xs font-semibold">{p.title || 'Ohne Titel'}</span>
                  <span className="truncate text-micro text-muted">
                    {POST_STATUS[p.status].label}
                    {p.targets.length > 0 && ` · ${platformsText(p)}`}
                  </span>
                </span>
              </button>
              <ActionMenu
                label={`Aktionen für ${p.title || 'Ohne Titel'}`}
                triggerClassName="absolute top-1/2 right-1 size-6 -translate-y-1/2 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 data-[popup-open]:opacity-100"
                trigger={<Ellipsis />}
                items={menuFor(p)}
              />
            </div>
          ))}
        </div>
      </Sidebar>

      <Main label="Kalender" className="flex flex-col gap-3.5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-3">
            <Button onClick={() => goToDay(new Date())}>Heute</Button>
            <span className="flex gap-0.5">
              <Button variant="ghost" size="icon" aria-label="Vorherige Woche" onClick={() => goToDay(addDays(weekStart, -7))}>
                <ChevronLeft />
              </Button>
              <Button variant="ghost" size="icon" aria-label="Nächste Woche" onClick={() => goToDay(addDays(weekStart, 7))}>
                <ChevronRight />
              </Button>
            </span>
            <h1 className="text-xl font-semibold">{weekTitle(weekStart)}</h1>
            <span className="text-muted">KW {isoWeek(weekStart)}</span>
          </div>
          <div className="flex items-center gap-3.5 text-xs text-muted">
            <span className="flex items-center gap-1.5">
              <span aria-hidden="true" className="size-2.5 rounded-[2px] border border-primary bg-accent-soft" />
              {POST_STATUS.scheduled.label}
            </span>
            <span className="flex items-center gap-1.5">
              <span aria-hidden="true" className="size-2.5 rounded-[2px] border border-line bg-surface-raised" />
              {POST_STATUS.published.label}
            </span>
            <span className="flex items-center gap-1.5">
              <span aria-hidden="true" className="size-2.5 rounded-[2px] border border-dashed border-line-strong" />
              {POST_STATUS.draft.label}
            </span>
            <span className="flex items-center gap-1.5">
              <span aria-hidden="true" className="size-2.5 rounded-[2px] border border-danger" />
              {POST_STATUS.failed.label}
            </span>
          </div>
        </div>

        {week.isError && !week.data ? (
          <ErrorState error={week.error} onRetry={() => void week.refetch()} title="Woche konnte nicht geladen werden" />
        ) : (
          <div className="relative overflow-hidden rounded-md border border-line bg-surface select-none" aria-busy={!weekReady || undefined}>
            <div className="grid grid-cols-[52px_repeat(7,minmax(0,1fr))] border-b border-line">
              <div />
              {Array.from({ length: 7 }, (_, i) => {
                const d = addDays(weekStart, i);
                return (
                  <div key={i} className={cn('flex items-baseline gap-1.5 border-l border-line px-2.5 py-2 text-xs text-muted', i === today && 'bg-accent-soft')}>
                    {WEEKDAYS[i]} <b className={cn('text-lg font-semibold text-text', i === today && 'text-primary')}>{d.getDate()}</b>
                    {i === today && 'heute'}
                  </div>
                );
              })}
            </div>
            <AllDayLane
              weekStart={weekStart}
              events={plan.events}
              holidays={plan.holidays}
              seriesSlots={plan.seriesSlots}
              onOpenEvent={(event) => setEventDraft({ event, date: event.starts_on })}
              onNewEvent={(date) => setEventDraft({ event: null, date })}
            />
            <div className="grid grid-cols-[52px_repeat(7,minmax(0,1fr))]">
              <div aria-hidden="true">
                {hours.map((h) => (
                  <div key={h} className="pt-0.5 pr-2 text-right font-mono text-micro text-muted" style={{ height: HOUR_PX }}>
                    {String(h).padStart(2, '0')}:00
                  </div>
                ))}
              </div>
              {Array.from({ length: 7 }, (_, day) => (
                <div
                  key={day}
                  ref={(el) => {
                    columns.current[day] = el;
                  }}
                  role="group"
                  aria-label={dayFmt.format(addDays(weekStart, day))}
                  className={cn('relative border-l border-line', day === today && 'bg-[color-mix(in_srgb,var(--accent)_4%,transparent)]')}
                  style={{
                    height: gridHeight,
                    backgroundImage: 'linear-gradient(var(--line) 1px, transparent 1px)',
                    backgroundSize: `100% ${HOUR_PX}px`,
                  }}
                >
                  {plan.heat && <HeatOverlay heat={plan.heat} day={day} startHour={START_HOUR} endHour={END_HOUR} hourPx={HOUR_PX} />}
                  {pastHeight(day) > 0 && (
                    <div aria-hidden="true" className="pointer-events-none absolute inset-x-0 top-0" style={{ height: pastHeight(day), background: PAST_BACKGROUND }} />
                  )}
                  {overflow
                    .filter((o) => o.day === day)
                    .map((o) => (
                      <OverflowChip key={o.key} overflow={o} menuFor={menuFor} onOpen={open} />
                    ))}
                  {placed
                    .filter((p) => p.day === day && !p.hidden)
                    .map((p) => {
                      const kind = kindOf(p.post);
                      const failedTargets = p.post.targets.filter((t) => t.status === 'failed');
                      const ytUploaded = p.post.status === 'scheduled' && p.post.targets.some((t) => t.channel.platform === 'youtube' && t.remote_id);
                      const isDragged = drag?.moved && drag.post.id === p.post.id;
                      const t = effectiveTime(p.post)!;
                      return (
                        <div
                          key={p.post.id}
                          className={cn('group absolute overflow-hidden rounded-sm', KIND_CLASS[kind], isDragged && 'opacity-40', pending === p.post.id && 'animate-pulse')}
                          style={{
                            top: p.top,
                            minHeight: EVENT_PX,
                            left: `calc(${(p.col / p.cols) * 100}% + 4px)`,
                            width: `calc(${100 / p.cols}% - 8px)`,
                          }}
                        >
                          <button
                            type="button"
                            onPointerDown={(e) => startDrag(e, p.post)}
                            onClick={() => open(p.post)}
                            title={canMove(p.post) ? 'Klicken zum Öffnen, ziehen zum Verschieben' : 'Klicken zum Öffnen'}
                            className={cn(
                              'flex size-full min-h-[inherit] cursor-pointer flex-col gap-[3px] border-0 bg-transparent py-[5px] pr-6 pl-[7px] text-left text-[11.5px] leading-[1.35] text-text',
                              canMove(p.post) && 'cursor-grab',
                            )}
                          >
                            <span className="truncate text-xs font-semibold">{p.post.title || 'Ohne Titel'}</span>
                            <span className="flex items-center gap-1 font-mono text-[10.5px] text-muted">
                              {p.clamped === 'early' && '↑ '}
                              {p.clamped === 'late' && '↓ '}
                              {formatTime(t)}
                              {postPlatforms(p.post).map((pl) => (
                                <PlatformIcon key={pl} platform={pl} label className="size-3" />
                              ))}
                            </span>
                            {failedTargets.length > 0 && (
                              <span className="truncate text-micro text-danger">{failedTargets.map((f) => PLATFORM_LABEL[f.channel.platform]).join(', ')} fehlgeschlagen</span>
                            )}
                            {ytUploaded && <span className="truncate text-micro text-primary">YouTube bereits hochgeladen</span>}
                          </button>
                          <ActionMenu
                            label={`Aktionen für ${p.post.title || 'Ohne Titel'}`}
                            triggerClassName="absolute top-0.5 right-0.5 size-5.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 data-[popup-open]:opacity-100 [&_svg]:size-3.5"
                            trigger={<Ellipsis />}
                            items={menuFor(p.post)}
                          />
                        </div>
                      );
                    })}
                  {ghost?.day === day && drag && (
                    <div
                      aria-hidden="true"
                      className={cn(
                        'pointer-events-none absolute inset-x-1 z-10 flex flex-col gap-0.5 rounded-sm border-2 border-dashed px-[7px] py-[5px] text-xs',
                        ghostPast ? 'border-danger bg-[color-mix(in_srgb,var(--danger)_10%,transparent)] text-danger' : 'border-primary bg-accent-soft',
                      )}
                      style={{ top: (ghost.minutes / 60) * HOUR_PX, height: EVENT_PX }}
                    >
                      <span className="truncate font-semibold">{drag.post.title || 'Ohne Titel'}</span>
                      <span className="font-mono text-[10.5px]">{ghostPast ? 'liegt in der Vergangenheit' : formatTime(ghost.at)}</span>
                    </div>
                  )}
                  {day === today && nowTop >= 0 && nowTop <= gridHeight && (
                    <>
                      <div aria-hidden="true" className="pointer-events-none absolute inset-x-0 z-[5] h-0.5 bg-primary" style={{ top: nowTop }} />
                      <div aria-hidden="true" className="pointer-events-none absolute -left-1 z-[5] size-2.5 rounded-full bg-primary" style={{ top: nowTop - 4 }} />
                    </>
                  )}
                </div>
              ))}
            </div>
            {!weekReady && (
              <div className="absolute inset-0 top-[37px] z-20 grid place-items-center bg-[color-mix(in_srgb,var(--surface)_60%,transparent)]">
                <span role="status" className="flex items-center gap-2 rounded-md bg-surface px-3 py-2 text-xs text-muted shadow-overlay">
                  <Spinner />
                  Woche wird geladen…
                </span>
              </div>
            )}
          </div>
        )}
        <p className="text-xs text-muted">
          Posts per Ziehen oder über „Verschieben…“ im Menü neu terminieren – das gilt für alle Kanäle. Posts vor {START_HOUR}:00 oder nach {END_HOUR}:00 stehen mit
          Pfeil am Rand.
        </p>
      </Main>
      {drag?.moved && !ghost && (
        <div
          aria-hidden="true"
          className="pointer-events-none fixed z-50 rounded-sm border border-primary bg-surface px-2 py-1 text-xs font-semibold shadow-overlay"
          style={{ left: drag.x + 8, top: drag.y + 8 }}
        >
          {drag.post.title || 'Ohne Titel'}
        </div>
      )}

      {eventDraft && <EventDialog key={eventDraft.event?.id ?? eventDraft.date} draft={eventDraft} channels={channels.data ?? []} onClose={() => setEventDraft(null)} />}
      <Dialog
        open={moveDialog !== null}
        onOpenChange={(o) => !o && setMoveDialog(null)}
        title={moveDialog && effectiveTime(moveDialog.post) ? 'Post verschieben' : 'Post einplanen'}
        description={moveDialog ? `„${moveDialog.post.title || 'Ohne Titel'}“ – der neue Termin gilt für alle Kanäle.` : undefined}
        footer={
          <>
            <Button onClick={() => setMoveDialog(null)}>Abbrechen</Button>
            <Button
              variant="primary"
              disabled={!dialogAt || dialogPast || pending !== null}
              onClick={() => {
                if (!moveDialog || !dialogAt) return;
                void move(moveDialog.post, dialogAt).then((ok) => ok && setMoveDialog(null));
              }}
            >
              {pending && <Spinner />}
              {moveDialog && effectiveTime(moveDialog.post) ? 'Verschieben' : 'Einplanen'}
            </Button>
          </>
        }
      >
        {moveDialog && (
          <div className="flex flex-col gap-3">
            <div className="grid grid-cols-2 gap-3">
              <div className="flex flex-col gap-1.5">
                <Label htmlFor={ids.date}>Datum</Label>
                <DatePicker id={ids.date} value={moveDialog.date} min={now} onChange={(date) => setMoveDialog((m) => m && { ...m, date })} />
              </div>
              <div className="flex flex-col gap-1.5">
                <Label htmlFor={ids.time}>Uhrzeit</Label>
                <TimePicker id={ids.time} value={moveDialog.time} onChange={(time) => setMoveDialog((m) => m && { ...m, time })} />
              </div>
            </div>
            {dialogPast && (
              <p role="alert" className="text-xs text-danger">
                Der Zeitpunkt liegt in der Vergangenheit.
              </p>
            )}
          </div>
        )}
      </Dialog>
    </>
  );
}

/** "+N": the posts of an overlap group that do not fit side by side, as a list in a popover. */
function OverflowChip({ overflow, menuFor, onOpen }: { overflow: Overflow; menuFor: (post: Post) => MenuAction[]; onOpen: (post: Post) => void }) {
  const n = overflow.posts.length;
  return (
    <Popover.Root>
      <Popover.Trigger
        className="absolute z-[2] flex cursor-pointer items-center justify-center rounded-sm border border-line-strong bg-surface-raised text-xs font-semibold text-text hover:border-primary data-[popup-open]:border-primary"
        style={{ top: overflow.top, height: EVENT_PX, left: `calc(${100 / MAX_COLS}% + 4px)`, width: `calc(${100 / MAX_COLS}% - 8px)` }}
        aria-label={`${n} weitere ${n === 1 ? 'Post' : 'Posts'} zur selben Zeit`}
        title={overflow.posts.map((p) => p.post.title || 'Ohne Titel').join(', ')}
      >
        +{n}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner sideOffset={4} align="start" className="z-50 outline-none">
          <Popover.Popup className={cn(popupSurface, 'flex w-72 flex-col gap-0.5')}>
            {overflow.posts.map((p) => {
              const t = effectiveTime(p.post)!;
              return (
                <div key={p.post.id} className="flex items-center gap-1 rounded-sm hover:bg-surface-raised">
                  <Popover.Close
                    className="flex min-w-0 flex-1 cursor-pointer flex-col items-start gap-0.5 border-0 bg-transparent px-2 py-1.5 text-left text-text"
                    onClick={() => onOpen(p.post)}
                  >
                    <span className="w-full truncate text-xs font-semibold">{p.post.title || 'Ohne Titel'}</span>
                    <span className="flex items-center gap-1 font-mono text-[10.5px] text-muted">
                      {formatTime(t)}
                      {postPlatforms(p.post).map((pl) => (
                        <PlatformIcon key={pl} platform={pl} label className="size-3" />
                      ))}
                      <span className="font-sans">· {POST_STATUS[p.post.status].label}</span>
                    </span>
                  </Popover.Close>
                  <ActionMenu label={`Aktionen für ${p.post.title || 'Ohne Titel'}`} triggerClassName="size-6 [&_svg]:size-3.5" trigger={<Ellipsis />} items={menuFor(p.post)} />
                </div>
              );
            })}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
