/**
 * Suggestion chips for the schedule: per channel the next good free slot and the usual best times, computed by
 * the Hub from the channel's own numbers (or platform defaults while there is too little data).
 */
import { ToggleChip } from '@fanout/ui/components/chip';
import { useQueries } from '@tanstack/react-query';
import { Sparkles } from 'lucide-react';
import { ChannelLabel } from '../../../components/ui';
import { toRfc3339 } from '../../../lib/format';
import { HubError } from '../../../lib/hub';
import { CONFIDENCE_LABEL, planning, planningKeys, WEEKDAY_SHORT, type Confidence } from '../../../lib/hub/planning';
import { enabledTargets, type Draft, type TargetDraft } from '../draft';

/** Next local date at ISO weekday (1 = Mon) and hour, at least an hour from now. */
export function nextOccurrence(weekday: number, hour: number, from = new Date()): Date {
  const d = new Date(from);
  d.setMinutes(0, 0, 0);
  d.setHours(hour);
  const current = ((d.getDay() + 6) % 7) + 1;
  let add = (weekday - current + 7) % 7;
  if (add === 0 && d.getTime() < from.getTime() + 3_600_000) add = 7;
  d.setDate(d.getDate() + add);
  return d;
}

const hh = (h: number) => `${String(h).padStart(2, '0')}:00`;

type Suggestion = { key: string; at: string; text: string; confidence: Confidence; title: string };

function useSuggestions(targets: TargetDraft[]) {
  const nextQueries = useQueries({
    queries: targets.map((t) => ({
      queryKey: planningKeys.nextBestTime(t.channel.id, 'now'),
      queryFn: () => planning.nextBestTime(t.channel.id),
      staleTime: 5 * 60_000,
      retry: false,
    })),
  });
  const bestQueries = useQueries({
    queries: targets.map((t) => ({
      queryKey: planningKeys.bestTimes(t.channel.id),
      queryFn: () => planning.bestTimes(t.channel.id),
      staleTime: 10 * 60_000,
      retry: false,
    })),
  });
  return targets.map((t, i) => {
    const next = nextQueries[i]!;
    const best = bestQueries[i]!;
    const list: Suggestion[] = [];
    if (next.data) {
      const at = new Date(next.data.at);
      list.push({
        key: 'next',
        at: next.data.at,
        text: `${WEEKDAY_SHORT[next.data.weekday - 1]} ${at.getDate()}.${at.getMonth() + 1}. ${hh(next.data.hour)} – nächste freie gute Zeit`,
        confidence: next.data.confidence,
        title: next.data.note,
      });
    }
    for (const r of best.data?.recommendations.slice(0, 3) ?? []) {
      const at = nextOccurrence(r.weekday, r.hour);
      if (list.some((s) => new Date(s.at).getTime() === at.getTime())) continue;
      list.push({
        key: `${r.weekday}-${r.hour}`,
        at: toRfc3339(at),
        text: `${WEEKDAY_SHORT[r.weekday - 1]} ${hh(r.hour)} – meist beste Zeit`,
        confidence: r.confidence,
        title: `${r.posts} eigene Posts zu dieser Zeit · ${r.source === 'default' ? 'Erfahrungswert der Plattform' : 'aus euren Zahlen'}`,
      });
    }
    const forbidden = [next.error, best.error].some((e) => e instanceof HubError && e.status === 403);
    const full = next.error instanceof HubError && next.error.status === 409;
    return { target: t, list, note: best.data?.note ?? next.data?.note ?? null, loading: next.isPending && best.isPending, forbidden, full };
  });
}

export function BestTimeSuggestions({ draft, update }: { draft: Draft; update: (fn: (d: Draft) => Draft) => void }) {
  const targets = enabledTargets(draft);
  const rows = useSuggestions(targets).filter((r) => !r.forbidden);
  if (targets.length === 0 || rows.length === 0) return null;

  const pick = (target: TargetDraft, at: string) =>
    update((d) => {
      if (d.mode === 'per_channel') {
        const t = d.targets[target.channel.id];
        return t ? { ...d, targets: { ...d.targets, [target.channel.id]: { ...t, scheduledAt: at } } } : d;
      }
      return { ...d, mode: 'shared', sharedAt: at };
    });

  const chosen = (target: TargetDraft) => (draft.mode === 'per_channel' ? draft.targets[target.channel.id]?.scheduledAt : draft.mode === 'shared' ? draft.sharedAt : null);

  return (
    <div className="flex flex-col gap-2 rounded-[5px] border border-line bg-surface-sunken px-3 py-2.5">
      <span className="flex items-center gap-1.5 text-ui font-semibold">
        <Sparkles aria-hidden="true" className="size-3.5 text-primary" />
        Gute Zeiten
        <span className="font-normal text-xs text-muted">{draft.mode === 'per_channel' ? '– gilt für den jeweiligen Kanal' : '– gilt für alle Kanäle'}</span>
      </span>
      {rows.map((r) => (
        <div key={r.target.channel.id} className="flex min-w-0 flex-wrap items-center gap-1.5">
          <ChannelLabel channel={r.target.channel} className="w-[150px] shrink-0 text-xs" />
          {r.loading && <span className="text-xs text-muted">wird berechnet…</span>}
          {r.full && r.list.length === 0 && <span className="text-xs text-muted">In den nächsten 14 Tagen ist keine gute Zeit mehr frei.</span>}
          {r.list.map((s) => {
            const pressed = !!chosen(r.target) && new Date(chosen(r.target)!).getTime() === new Date(s.at).getTime();
            return (
              <ToggleChip key={s.key} pressed={pressed} title={s.title} onClick={() => pick(r.target, s.at)}>
                {s.text}, <span className={s.confidence === 'low' ? 'text-muted' : undefined}>{CONFIDENCE_LABEL[s.confidence]}</span>
              </ToggleChip>
            );
          })}
          {r.note && r.list.length > 0 && (
            <span className="w-full pl-[156px] text-micro text-muted" title={r.note}>
              {r.note}
            </span>
          )}
        </div>
      ))}
    </div>
  );
}
