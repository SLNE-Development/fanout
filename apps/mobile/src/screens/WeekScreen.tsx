import { cn } from '@fanout/ui/cn';
import { PlatformDot } from '@fanout/ui/components/misc';
import { ErrorState, LoadingState } from '@fanout/ui/components/state';
import { formatTime } from '@fanout/ui/format';
import { useQueries, useQuery } from '@tanstack/react-query';
import { CalendarHeart, ChevronLeft, ChevronRight, Flag, Repeat } from 'lucide-react';
import { useEffect } from 'react';
import { api, keys, type CalendarEvent, type Holiday, type Post, type Series, type Slot, type Target } from '../api';
import { StatusBadge } from '../components/common';
import { AccountButton, Hints, TopBar } from '../components/Shell';
import { addDays, isoDate, isoWeek, startOfWeek, targetTime } from '../lib';
import { Link, setSearchParams, useLocation } from '../router';

const WEEKDAY = new Intl.DateTimeFormat('de-DE', { weekday: 'long' });
const DAY = new Intl.DateTimeFormat('de-DE', { day: 'numeric', month: 'long' });

type Entry = { post: Post; at: string; targets: Target[] };

/** Posts per local day: one entry per post and time (targets planned for the same minute are grouped). */
function entriesByDay(posts: Post[], from: Date, to: Date): Map<string, Entry[]> {
  const map = new Map<string, Entry[]>();
  for (const post of posts) {
    const groups = new Map<string, Target[]>();
    for (const t of post.targets) {
      const at = targetTime(post, t);
      if (!at) continue;
      groups.set(at, [...(groups.get(at) ?? []), t]);
    }
    if (post.targets.length === 0 && post.scheduled_at) groups.set(post.scheduled_at, []);
    for (const [at, targets] of groups) {
      const d = new Date(at);
      if (d < from || d >= to) continue;
      const key = isoDate(d);
      map.set(key, [...(map.get(key) ?? []), { post, at, targets }]);
    }
  }
  for (const list of map.values()) list.sort((a, b) => a.at.localeCompare(b.at));
  return map;
}

type SeriesSlot = { series: Series; slot: Slot };

/** One series slot: filled ones open their post, missing (past) and open (future) ones are dashed. */
function SlotChip({ series, slot }: SeriesSlot) {
  const color = series.color ?? 'var(--muted)';
  const time = formatTime(slot.at);
  const filled = slot.status === 'filled' && slot.post;
  const content = (
    <>
      <Repeat aria-hidden="true" className="size-4 shrink-0" style={{ color }} />
      <span className="w-12 shrink-0 font-mono text-xs">{time}</span>
      <span className="min-w-0 flex-1 truncate">
        {series.name}
        {filled && slot.post!.episode ? ` #${slot.post!.episode}` : ''}
      </span>
      <span className={cn('shrink-0 text-xs', slot.status === 'missing' ? 'font-semibold text-danger' : 'text-muted')}>
        {filled ? 'belegt' : slot.status === 'missing' ? 'fehlt' : 'offen'}
      </span>
    </>
  );
  const className = cn(
    'flex items-center gap-2 rounded-md border px-3 py-2 text-sm',
    filled ? 'border-solid active:bg-surface-raised' : 'border-dashed',
    slot.status === 'missing' && 'border-danger/60',
  );
  const style = { borderColor: slot.status === 'missing' ? undefined : color, background: filled ? `color-mix(in srgb, ${color} 12%, transparent)` : undefined };
  const label = filled
    ? `${series.name}: ${slot.post!.title || 'Ohne Titel'}`
    : slot.status === 'missing'
      ? `${series.name}: Folge um ${time} fehlt`
      : `${series.name}: Folge um ${time} noch offen`;
  return filled ? (
    <Link to={`/post/${slot.post!.id}`} className={className} style={style} title={label} aria-label={label}>
      {content}
    </Link>
  ) : (
    <p className={className} style={style} title={label}>
      {content}
    </p>
  );
}

function eventsOn(events: CalendarEvent[], day: string): CalendarEvent[] {
  return events.filter((e) => e.starts_on <= day && (e.ends_on ?? e.starts_on) >= day);
}

/** Read-only week list: planned and published posts per day, series slots, calendar entries and public holidays. */
export function WeekScreen() {
  const { search } = useLocation();
  const offset = Number.parseInt(search.get('woche') ?? '0', 10) || 0;
  const monday = addDays(startOfWeek(new Date()), offset * 7);
  const next = addDays(monday, 7);
  const from = isoDate(monday);
  const to = isoDate(addDays(monday, 6));

  useEffect(() => {
    document.title = 'Woche · Fanout';
  }, []);

  const posts = useQuery({
    queryKey: keys.posts(`week:${from}`),
    queryFn: () => api.posts({ from: monday.toISOString(), to: next.toISOString() }),
  });
  const calendar = useQuery({ queryKey: keys.calendar(from), queryFn: () => api.calendar(from, to) });
  // Series slots like the Studio calendar: which episodes are planned, which are still open or were missed.
  const series = useQuery({ queryKey: keys.series, queryFn: () => api.series(), staleTime: 60_000 });
  const activeSeries = (series.data ?? []).filter((x) => x.active);
  const slotQueries = useQueries({
    queries: activeSeries.map((x) => ({ queryKey: keys.seriesSlots(x.id, from), queryFn: () => api.seriesSlots(x.id, from, to) })),
  });
  const seriesSlots: SeriesSlot[] = activeSeries.flatMap((x, i) => (slotQueries[i]?.data?.slots ?? []).map((slot) => ({ series: x, slot })));

  const byDay = posts.data ? entriesByDay(posts.data, monday, next) : new Map<string, Entry[]>();
  const today = isoDate(new Date());
  const days = Array.from({ length: 7 }, (_, i) => addDays(monday, i));
  const holidays = (calendar.data?.holidays ?? []).filter((h: Holiday) => h.nationwide);

  return (
    <>
      <TopBar title="Woche" actions={<AccountButton />} />
      <Hints />
      <div
        className="sticky z-20 flex items-center gap-2 border-b border-line bg-canvas/95 px-safe py-2 backdrop-blur-md"
        style={{ top: 'calc(3.25rem + 1px + env(safe-area-inset-top))' }}
      >
        <button
          type="button"
          aria-label="Vorige Woche"
          onClick={() => setSearchParams({ woche: String(offset - 1) })}
          className="grid size-11 cursor-pointer place-items-center rounded-md border border-line bg-surface"
        >
          <ChevronLeft className="size-5" />
        </button>
        <div className="flex-1 text-center">
          <p className="font-semibold">KW {isoWeek(monday)}</p>
          <p className="text-xs text-muted">
            {DAY.format(monday)} – {DAY.format(addDays(monday, 6))}
          </p>
        </div>
        <button
          type="button"
          aria-label="Nächste Woche"
          onClick={() => setSearchParams({ woche: String(offset + 1) })}
          className="grid size-11 cursor-pointer place-items-center rounded-md border border-line bg-surface"
        >
          <ChevronRight className="size-5" />
        </button>
      </div>
      {offset !== 0 && (
        <button type="button" onClick={() => setSearchParams({ woche: null })} className="mx-auto mt-2 block cursor-pointer text-sm text-primary">
          Zur aktuellen Woche
        </button>
      )}

      <main className="flex flex-col gap-4 px-safe py-3">
        {posts.isPending && <LoadingState />}
        {posts.isError && <ErrorState error={posts.error} onRetry={() => void posts.refetch()} />}
        {posts.isSuccess &&
          days.map((d) => {
            const key = isoDate(d);
            const entries = byDay.get(key) ?? [];
            const events = eventsOn(calendar.data?.events ?? [], key);
            const dayHolidays = holidays.filter((h) => h.date === key);
            const daySlots = seriesSlots.filter((x) => x.slot.date === key).sort((a, b) => a.slot.at.localeCompare(b.slot.at));
            const isToday = key === today;
            return (
              <section key={key} aria-label={`${WEEKDAY.format(d)}, ${DAY.format(d)}`}>
                <h2 className={cn('mb-1.5 flex items-baseline gap-2 text-sm', isToday ? 'text-primary' : 'text-muted')}>
                  <span className="font-semibold">{WEEKDAY.format(d)}</span>
                  <span>{DAY.format(d)}</span>
                  {isToday && <span className="text-xs font-semibold">· heute</span>}
                </h2>
                <div className="flex flex-col gap-1.5">
                  {dayHolidays.map((h) => (
                    <p key={h.name} className="flex items-center gap-2 rounded-md bg-surface-sunken px-3 py-2 text-sm">
                      <Flag aria-hidden="true" className="size-4 text-muted" />
                      {h.name}
                    </p>
                  ))}
                  {events.map((e) => (
                    <p key={e.id} className="flex items-center gap-2 rounded-md bg-accent-soft px-3 py-2 text-sm">
                      <CalendarHeart aria-hidden="true" className="size-4 text-primary" />
                      <span className="min-w-0 flex-1 truncate">{e.title}</span>
                      {e.channel && <PlatformDot platform={e.channel.platform} label={false} />}
                    </p>
                  ))}
                  {daySlots.map((x) => (
                    <SlotChip key={`${x.series.id}-${x.slot.at}`} series={x.series} slot={x.slot} />
                  ))}
                  {entries.map((entry) => (
                    <Link
                      key={`${entry.post.id}-${entry.at}`}
                      to={`/post/${entry.post.id}`}
                      className="flex items-center gap-3 rounded-lg border border-line bg-surface px-3 py-2.5 active:bg-surface-raised"
                    >
                      <span className="w-12 shrink-0 font-mono text-sm font-semibold">{formatTime(entry.at)}</span>
                      <div className="min-w-0 flex-1">
                        <p className="truncate font-medium">{entry.post.title || 'Ohne Titel'}</p>
                        <span className="mt-0.5 flex flex-wrap gap-x-2.5 text-xs text-muted">
                          {entry.targets.map((t) => (
                            <PlatformDot key={t.id} platform={t.channel.platform} label={t.channel.display_name} />
                          ))}
                        </span>
                      </div>
                      <StatusBadge status={entry.post.status} />
                    </Link>
                  ))}
                  {entries.length === 0 && events.length === 0 && dayHolidays.length === 0 && daySlots.length === 0 && (
                    <p className="px-1 text-sm text-muted/70">Nichts geplant</p>
                  )}
                </div>
              </section>
            );
          })}
      </main>
    </>
  );
}
