/**
 * "Serie & Folge" card: assigns the post to a recurring format and shows that format's checklist. Ticks are kept
 * on this computer (per post); the Hub stores only the series and the episode number.
 */
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { Input } from '@fanout/ui/components/input';
import { Select } from '@fanout/ui/components/select';
import { useQuery } from '@tanstack/react-query';
import { useId, useState } from 'react';
import { FieldHead } from '../../../components/ui';
import { cadenceLabel, planning, planningKeys } from '../../../lib/hub/planning';
import type { Draft } from '../draft';

const NONE = '__none__';

function checklistKey(postId: string) {
  return `fanout.checklist.${postId}`;
}

function readTicks(postId: string): Record<string, boolean> {
  try {
    return JSON.parse(localStorage.getItem(checklistKey(postId)) ?? '{}') as Record<string, boolean>;
  } catch {
    return {};
  }
}

export function SeriesSection({ postId, draft, update, readOnly }: { postId: string; draft: Draft; update: (fn: (d: Draft) => Draft) => void; readOnly: boolean }) {
  const ids = { series: useId(), episode: useId() };
  const series = useQuery({ queryKey: planningKeys.series, queryFn: () => planning.series(), staleTime: 60_000 });
  const [ticks, setTicks] = useState<Record<string, boolean>>(() => readTicks(postId));
  const current = series.data?.find((s) => s.id === draft.seriesId) ?? null;
  // Hubs without series answer 404 – then the card stays away.
  if (series.isError && !series.data) return null;
  if (series.data && series.data.length === 0 && !draft.seriesId) return null;

  const toggle = (label: string, value: boolean) => {
    const next = { ...ticks, [label]: value };
    setTicks(next);
    try {
      localStorage.setItem(checklistKey(postId), JSON.stringify(next));
    } catch {
      // Ticks are a convenience; ignore a full storage.
    }
  };
  const done = current ? current.checklist.filter((c) => ticks[c.label]).length : 0;

  return (
    <Card id="sec-series" aria-labelledby="sec-series-title">
      <CardHeader title={<span id="sec-series-title">Serie & Folge</span>} meta={current ? cadenceLabel(current.cadence) : 'wiederkehrendes Format (optional)'} />
      <CardBody className="flex flex-col gap-3.5">
        <div className="grid grid-cols-[minmax(0,1fr)_140px] gap-3">
          <div className="flex min-w-0 flex-col gap-1.5">
            <FieldHead label="Serie" htmlFor={ids.series} />
            <Select
              id={ids.series}
              value={draft.seriesId ?? NONE}
              readOnly={readOnly}
              onChange={(v) => update((d) => ({ ...d, seriesId: v === NONE ? null : v, episode: v === NONE ? null : d.episode }))}
              options={[
                { value: NONE, label: 'Keine Serie' },
                ...(series.data ?? []).map((s) => ({
                  value: s.id,
                  label: (
                    <span className="flex items-center gap-2">
                      <span aria-hidden="true" className="size-2.5 rounded-full" style={{ background: s.color ?? 'var(--muted)' }} />
                      {s.name}
                      {!s.active && <span className="text-muted">(pausiert)</span>}
                    </span>
                  ),
                })),
              ]}
            />
          </div>
          <div className="flex min-w-0 flex-col gap-1.5">
            <FieldHead label="Folge" htmlFor={ids.episode} />
            <Input
              id={ids.episode}
              type="number"
              min={1}
              max={100000}
              disabled={!draft.seriesId}
              readOnly={readOnly}
              value={draft.episode ?? ''}
              placeholder="Nr."
              onChange={(e) => {
                const n = Number(e.target.value);
                update((d) => ({ ...d, episode: e.target.value === '' || !Number.isFinite(n) ? null : Math.min(100000, Math.max(1, Math.round(n))) }));
              }}
            />
          </div>
        </div>
        {current && current.checklist.length > 0 && (
          <div className="flex flex-col gap-1.5">
            <span className="text-ui font-semibold">
              Checkliste{' '}
              <span className="font-normal text-xs text-muted">
                {done} von {current.checklist.length} erledigt · nur auf diesem Computer
              </span>
            </span>
            {current.checklist.map((c) => (
              <label key={c.label} className="flex cursor-pointer items-center gap-2 text-sm">
                <Checkbox checked={!!ticks[c.label]} onCheckedChange={(v) => toggle(c.label, !!v)} />
                <span className={ticks[c.label] ? 'text-muted line-through' : undefined}>{c.label}</span>
              </label>
            ))}
          </div>
        )}
      </CardBody>
    </Card>
  );
}
