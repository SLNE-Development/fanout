import { Button } from '@fanout/ui/components/button';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { PLATFORM_LABEL, PlatformDot } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { ChevronLeft, ChevronRight, LoaderCircle } from 'lucide-react';
import { useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import { PostThumb } from '../components/PostThumb';
import { Main, SideLabel, Sidebar } from '../components/Shell';
import { ErrorState, PanelHeader } from '../components/ui';
import { useConfirm } from '../lib/confirm';
import { formatTime, isoDate, sameDay, toRfc3339 } from '../lib/format';
import { hub, PLATFORMS, type Platform, type Post } from '../lib/hub';
import { canEditPost, canOnAll } from '../lib/permissions';
import { effectiveTime, isEditableStatus, isFailed } from '../lib/posts';
import { invalidatePosts, keys } from '../lib/query';
import { useRouter } from '../lib/router';
import { useSession } from '../lib/session';
import { useToast } from '../lib/toast';

const START_HOUR = 8;
const END_HOUR = 22;
const HOUR_PX = 44;
const EVENT_PX = 58;
const SNAP_MIN = 15;
const DAY_MS = 86_400_000;

const monthFmt = new Intl.DateTimeFormat('de-DE', { month: 'long', year: 'numeric' });
const dayFmt = new Intl.DateTimeFormat('de-DE', { weekday: 'long', day: 'numeric', month: 'long' });
const WEEKDAYS = ['Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa', 'So'];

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

type Placed = { post: Post; day: number; top: number; col: number; cols: number; clamped: 'early' | 'late' | null };

/** Positions posts in the week grid; overlapping posts share the column width. */
function layout(posts: Post[], weekStart: Date): Placed[] {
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
      cluster.forEach((c) => (c.cols = cols));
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
  return placed;
}

type Drag = { post: Post; offsetY: number; x: number; y: number; moved: boolean; startX: number; startY: number };

export function Calendar() {
  const { me } = useSession();
  const { navigate } = useRouter();
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const [weekStart, setWeekStart] = useState(() => startOfWeek(new Date()));
  const [month, setMonth] = useState(() => new Date(new Date().getFullYear(), new Date().getMonth(), 1));
  const [hidden, setHidden] = useState<Set<Platform>>(new Set());
  const [now, setNow] = useState(() => new Date());
  const [drag, setDrag] = useState<Drag | null>(null);
  const [pending, setPending] = useState<string | null>(null);
  const columns = useRef<(HTMLDivElement | null)[]>([]);
  const suppressClick = useRef(false);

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

  const visible = (p: Post) => p.targets.length === 0 || p.targets.some((t) => !hidden.has(t.channel.platform));
  const placed = useMemo(
    () => layout((week.data ?? []).filter((p) => p.targets.length === 0 || p.targets.some((t) => !hidden.has(t.channel.platform))), weekStart),
    [week.data, weekStart, hidden],
  );
  const unscheduled = (all.data ?? []).filter((p) => isEditableStatus(p) && !effectiveTime(p) && visible(p));
  const busyDays = new Set((monthPosts.data ?? []).map((p) => effectiveTime(p)).filter((t): t is string => !!t).map((t) => isoDate(new Date(t))));

  const canMove = (p: Post) => {
    const channels = p.targets.map((t) => t.channel.id);
    // Unschedule returns the post to "approved", so re-scheduling needs only post.publish.
    if (p.status === 'scheduled') return canOnAll(me, 'post.publish', channels);
    return isEditableStatus(p) && canEditPost(me, p);
  };

  const move = async (post: Post, at: Date) => {
    if (at.getTime() < Date.now()) {
      toast({ tone: 'error', title: 'Zeitpunkt liegt in der Vergangenheit', description: 'Ziehe den Post auf einen späteren Termin.' });
      return;
    }
    const prev = effectiveTime(post);
    if (prev && Math.abs(new Date(prev).getTime() - at.getTime()) < 60_000) return;
    if (post.status === 'approved') {
      const ok = await confirm({
        title: 'Freigegebenen Post verschieben?',
        description: 'Eine Änderung setzt den Post auf „Entwurf“ zurück; danach ist eine neue Freigabe nötig.',
        confirmLabel: 'Verschieben',
      });
      if (!ok) return;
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
      toast({ tone: 'success', title: 'Termin verschoben', description: `${post.title || 'Ohne Titel'} · ${at.toLocaleString('de-DE', { weekday: 'short', day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' })}` });
    } catch (err) {
      fail('Verschieben fehlgeschlagen', err);
    } finally {
      setPending(null);
      invalidatePosts(post.id);
    }
  };

  /** Day column and time under the pointer, snapped to 15 minutes. */
  const dropTarget = (d: Drag): { day: number; minutes: number } | null => {
    for (let i = 0; i < 7; i++) {
      const rect = columns.current[i]?.getBoundingClientRect();
      if (!rect || d.x < rect.left || d.x > rect.right || d.y < rect.top - 20 || d.y > rect.bottom + 20) continue;
      const top = d.y - d.offsetY - rect.top;
      const raw = (top / HOUR_PX) * 60;
      const minutes = Math.min(Math.max(Math.round(raw / SNAP_MIN) * SNAP_MIN, 0), (END_HOUR - START_HOUR) * 60 - SNAP_MIN);
      return { day: i, minutes };
    }
    return null;
  };

  // Window listeners read the latest values through refs so they stay registered for the whole drag.
  const dragRef = useRef<Drag | null>(null);
  dragRef.current = drag;
  const finishRef = useRef<(d: Drag, x: number, y: number) => void>(() => undefined);
  finishRef.current = (d, x, y) => {
    const target = dropTarget({ ...d, x, y });
    if (!target) return;
    const at = addDays(weekStart, target.day);
    at.setHours(START_HOUR, target.minutes, 0, 0);
    void move(d.post, at);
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

  const ghost = drag?.moved ? dropTarget(drag) : null;
  const today = weekStart.getTime() <= now.getTime() && now.getTime() < weekEnd.getTime() ? (now.getDay() + 6) % 7 : -1;
  const nowTop = ((now.getHours() - START_HOUR) * 60 + now.getMinutes()) * (HOUR_PX / 60);
  const hours = Array.from({ length: END_HOUR - START_HOUR }, (_, i) => START_HOUR + i);
  const gridHeight = hours.length * HOUR_PX;

  const goToDay = (d: Date) => {
    setWeekStart(startOfWeek(d));
    setMonth(new Date(d.getFullYear(), d.getMonth(), 1));
  };

  return (
    <>
      <Sidebar label="Monat, Filter und Entwürfe" collapseKey="calendar">
        <PanelHeader
          title={<span className="capitalize">{monthFmt.format(month)}</span>}
          actions={
            <>
              <Button variant="ghost" size="icon" aria-label="Vorheriger Monat" onClick={() => setMonth(new Date(month.getFullYear(), month.getMonth() - 1, 1))}>
                <ChevronLeft />
              </Button>
              <Button variant="ghost" size="icon" aria-label="Nächster Monat" onClick={() => setMonth(new Date(month.getFullYear(), month.getMonth() + 1, 1))}>
                <ChevronRight />
              </Button>
            </>
          }
        />
        <div className="grid grid-cols-7 gap-0.5 px-2.5 pb-2 text-center text-[11.5px]" role="grid" aria-label={`Monat ${monthFmt.format(month)}`}>
          {WEEKDAYS.map((d) => (
            <span key={d} role="columnheader" className="grid h-6.5 place-items-center text-[10.5px] font-semibold text-muted">
              {d}
            </span>
          ))}
          {Array.from({ length: 42 }, (_, i) => {
            const d = addDays(gridStart, i);
            const inWeek = d >= weekStart && d < weekEnd;
            const isToday = sameDay(d, now);
            return (
              <button
                key={i}
                type="button"
                role="gridcell"
                onClick={() => goToDay(d)}
                aria-label={`${dayFmt.format(d)}${busyDays.has(isoDate(d)) ? ', mit Posts' : ''}`}
                aria-current={isToday ? 'date' : undefined}
                className={cn(
                  'grid h-6.5 cursor-pointer place-items-center rounded-sm border-0 bg-transparent p-0 text-text hover:bg-surface-raised',
                  d.getMonth() !== month.getMonth() && 'text-muted',
                  inWeek && 'bg-surface-raised',
                  busyDays.has(isoDate(d)) && 'shadow-[inset_0_-2px_0_var(--accent)]',
                  isToday && 'bg-primary font-semibold text-primary-foreground hover:bg-primary',
                )}
              >
                {d.getDate()}
              </button>
            );
          })}
        </div>
        <SideLabel>Kanäle</SideLabel>
        <div className="flex flex-col gap-2 px-3">
          {PLATFORMS.map((p) => (
            <label key={p} className="flex cursor-pointer items-center gap-2 text-xs">
              <Checkbox
                checked={!hidden.has(p)}
                onCheckedChange={(v) =>
                  setHidden((s) => {
                    const n = new Set(s);
                    if (v) n.delete(p);
                    else n.add(p);
                    return n;
                  })
                }
              />
              <PlatformDot platform={p} />
            </label>
          ))}
        </div>
        <SideLabel className="mt-1.5">Noch ohne Termin</SideLabel>
        <div className="flex flex-col gap-1.5 px-2.5 pb-4">
          {all.isPending && <p className="text-xs text-muted">Lädt…</p>}
          {all.isError && <p className="text-xs text-danger">Entwürfe konnten nicht geladen werden.</p>}
          {all.data && unscheduled.length === 0 && <p className="text-xs text-muted">Alle Entwürfe haben einen Termin.</p>}
          {unscheduled.map((p) => (
            <button
              key={p.id}
              type="button"
              onPointerDown={(e) => startDrag(e, p, EVENT_PX / 2)}
              onClick={() => open(p)}
              className={cn(
                'flex w-full cursor-pointer items-center gap-2.5 rounded-md border border-line bg-surface-raised px-2.5 py-2 text-left text-text select-none hover:border-line-strong',
                canMove(p) && 'cursor-grab',
                drag?.post.id === p.id && drag.moved && 'opacity-50',
              )}
            >
              <PostThumb post={p} className="h-10 w-[26px] shrink-0" showMeta={false} />
              <span className="flex min-w-0 flex-col gap-0.5">
                <span className="truncate text-xs font-semibold">{p.title || 'Ohne Titel'}</span>
                <span className="truncate text-[11px] text-muted">
                  {p.status === 'draft' ? 'Entwurf' : p.status === 'in_review' ? 'Zur Freigabe' : 'Freigegeben'}
                  {canMove(p) ? ' · ziehen zum Planen' : p.targets.length > 0 ? ` · ${p.targets.map((t) => PLATFORM_LABEL[t.channel.platform].slice(0, 2).toUpperCase()).join(', ')}` : ''}
                </span>
              </span>
            </button>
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
            {week.isFetching && <LoaderCircle aria-label="Lädt" className="size-4 animate-spin text-muted" />}
          </div>
          <div className="flex items-center gap-3.5 text-xs text-muted">
            <span className="flex items-center gap-1.5">
              <span aria-hidden="true" className="size-2.5 rounded-[2px] border border-primary bg-accent-soft" />
              geplant
            </span>
            <span className="flex items-center gap-1.5">
              <span aria-hidden="true" className="size-2.5 rounded-[2px] border border-line bg-surface-raised" />
              live
            </span>
            <span className="flex items-center gap-1.5">
              <span aria-hidden="true" className="size-2.5 rounded-[2px] border border-dashed border-line-strong" />
              Entwurf
            </span>
            <span className="flex items-center gap-1.5">
              <span aria-hidden="true" className="size-2.5 rounded-[2px] border border-danger" />
              Fehler
            </span>
          </div>
        </div>

        {week.isError ? (
          <ErrorState error={week.error} onRetry={() => void week.refetch()} title="Woche konnte nicht geladen werden" />
        ) : (
          <div className="overflow-hidden rounded-md border border-line bg-surface select-none">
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
            <div className="grid grid-cols-[52px_repeat(7,minmax(0,1fr))]">
              <div aria-hidden="true">
                {hours.map((h) => (
                  <div key={h} className="pt-0.5 pr-2 text-right font-mono text-[11px] text-muted" style={{ height: HOUR_PX }}>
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
                  {placed
                    .filter((p) => p.day === day)
                    .map((p) => {
                      const kind = kindOf(p.post);
                      const failedTargets = p.post.targets.filter((t) => t.status === 'failed');
                      const ytUploaded = p.post.status === 'scheduled' && p.post.targets.some((t) => t.channel.platform === 'youtube' && t.remote_id);
                      const dragging = drag?.moved && drag.post.id === p.post.id;
                      const t = effectiveTime(p.post)!;
                      return (
                        <button
                          key={p.post.id}
                          type="button"
                          onPointerDown={(e) => startDrag(e, p.post)}
                          onClick={() => open(p.post)}
                          title={canMove(p.post) ? 'Klicken zum Öffnen, ziehen zum Verschieben' : 'Klicken zum Öffnen'}
                          className={cn(
                            'absolute flex cursor-pointer flex-col gap-[3px] overflow-hidden rounded-sm px-[7px] py-[5px] text-left text-[11.5px] leading-[1.35] text-text',
                            KIND_CLASS[kind],
                            canMove(p.post) && 'cursor-grab',
                            dragging && 'opacity-40',
                            pending === p.post.id && 'animate-pulse',
                          )}
                          style={{
                            top: p.top,
                            minHeight: EVENT_PX,
                            left: `calc(${(p.col / p.cols) * 100}% + 4px)`,
                            width: `calc(${100 / p.cols}% - 8px)`,
                          }}
                        >
                          <span className="truncate text-xs font-semibold">{p.post.title || 'Ohne Titel'}</span>
                          <span className="flex items-center gap-1 font-mono text-[10.5px] text-muted">
                            {p.clamped === 'early' && '↑ '}
                            {p.clamped === 'late' && '↓ '}
                            {formatTime(t)}
                            {p.post.targets.map((tg) => (
                              <PlatformDot key={tg.id} platform={tg.channel.platform} label={false} />
                            ))}
                          </span>
                          {failedTargets.length > 0 && (
                            <span className="truncate text-[11px] text-danger">{failedTargets.map((f) => PLATFORM_LABEL[f.channel.platform]).join(', ')} fehlgeschlagen</span>
                          )}
                          {ytUploaded && <span className="truncate text-[11px] text-primary">YouTube bereits hochgeladen</span>}
                        </button>
                      );
                    })}
                  {ghost?.day === day && drag && (
                    <div
                      aria-hidden="true"
                      className="pointer-events-none absolute inset-x-1 z-10 flex flex-col gap-0.5 rounded-sm border-2 border-dashed border-primary bg-accent-soft px-[7px] py-[5px] text-xs"
                      style={{ top: (ghost.minutes / 60) * HOUR_PX, height: EVENT_PX }}
                    >
                      <span className="truncate font-semibold">{drag.post.title || 'Ohne Titel'}</span>
                      <span className="font-mono text-[10.5px]">
                        {String(START_HOUR + Math.floor(ghost.minutes / 60)).padStart(2, '0')}:{String(ghost.minutes % 60).padStart(2, '0')}
                      </span>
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
          </div>
        )}
        <p className="text-xs text-muted">
          Ziehen verschiebt den Termin für alle Kanäle; Entwürfe aus der Seitenleiste lassen sich direkt einplanen. Bei YouTube aktualisiert der Hub dann{' '}
          <span className="font-mono">publishAt</span>, bei TikTok und Instagram den Job. Posts vor {START_HOUR}:00 oder nach {END_HOUR}:00 stehen mit Pfeil am Rand.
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
    </>
  );
}
