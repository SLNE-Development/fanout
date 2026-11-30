import { formatCompact, formatDateTime, formatDay, formatNumber, formatShortDateTime, plural } from '@fanout/ui/format';
import { Notice } from '@fanout/ui/components/notice';
import { ErrorState, LoadingState } from '@fanout/ui/components/state';
import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { EmptyState, PLATFORM_LABEL, Segmented } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { ArrowLeft, ChartLine } from 'lucide-react';
import { useMemo, useState, type ReactNode } from 'react';
import { CartesianGrid, Legend, Line, LineChart, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts';
import { axisTick, PLATFORM_COLOR, tickCompact, tooltipLabelStyle, tooltipStyle, valueInt } from '../components/charts';
import { PostThumb } from '../components/PostThumb';
import { Main } from '../components/Shell';
import { KpiCard, PlatformLabel, StatusBadge } from '../components/ui';
import { PLATFORM_ABBR, YOUTUBE_TRAFFIC_SOURCES } from '../lib/constants';
import { aspectLabel, formatDuration, formatPercent } from '../lib/format';
import { errorMessage, hub, PLATFORMS, type Metrics, type Platform, type PostAnalytics } from '../lib/hub';
import { keys } from '../lib/query';
import { useRouter } from '../lib/router';
import { CompareView } from './analytics/CompareView';
import { RetentionFrames } from './analytics/RetentionFrames';

type MetricKey = 'views' | 'likes' | 'comments' | 'shares';

function sumMetrics(list: (Metrics | null)[]): Metrics {
  const sumNullable = (k: keyof Metrics) => list.reduce<number | null>((s, m) => (m && m[k] !== null ? (s ?? 0) + (m[k] as number) : s), null);
  const withViews = list.filter((m): m is Metrics => !!m && m.avg_view_duration_s !== null && m.views > 0);
  const totalViews = withViews.reduce((s, m) => s + m.views, 0);
  return {
    views: list.reduce((s, m) => s + (m?.views ?? 0), 0),
    likes: list.reduce((s, m) => s + (m?.likes ?? 0), 0),
    comments: list.reduce((s, m) => s + (m?.comments ?? 0), 0),
    shares: list.reduce((s, m) => s + (m?.shares ?? 0), 0),
    saves: sumNullable('saves'),
    reach: sumNullable('reach'),
    watch_time_minutes: sumNullable('watch_time_minutes'),
    avg_view_duration_s: totalViews > 0 ? withViews.reduce((s, m) => s + m.avg_view_duration_s! * m.views, 0) / totalViews : null,
  };
}

function byPlatform(data: PostAnalytics | undefined): Partial<Record<Platform, Metrics>> {
  const out: Partial<Record<Platform, Metrics>> = {};
  for (const p of PLATFORMS) {
    const targets = (data?.targets ?? []).filter((t) => t.channel.platform === p);
    if (targets.length > 0) out[p] = sumMetrics(targets.map((t) => t.latest));
  }
  return out;
}

function Stat({ label, value, sub }: { label: string; value: ReactNode; sub?: ReactNode }) {
  return (
    <div className="flex flex-col">
      <span className="text-xs text-muted">{label}</span>
      <span className="text-lg font-semibold">
        {value} {sub && <span className="text-xs font-normal text-muted">{sub}</span>}
      </span>
    </div>
  );
}

/** Readable x-axis ticks: whole days for longer ranges, every few hours for the first days. */
function timeTicks(min: number | undefined, max: number | undefined): { values?: number[]; format: (v: number) => string } {
  if (min === undefined || max === undefined || max <= min) return { format: formatDay };
  const hours = (max - min) / 3_600_000;
  const values: number[] = [];
  if (hours <= 48) {
    const step = hours <= 12 ? 2 : 6;
    const start = new Date(min);
    start.setMinutes(0, 0, 0);
    start.setHours(Math.ceil(start.getHours() / step) * step);
    for (let t = start.getTime(); t <= max; t += step * 3_600_000) values.push(t);
    return { values, format: formatShortDateTime };
  }
  const stepDays = Math.max(1, Math.ceil(hours / 24 / 8));
  const start = new Date(min);
  start.setHours(24, 0, 0, 0);
  for (let d = new Date(start); d.getTime() <= max; d.setDate(d.getDate() + stepDays)) values.push(d.getTime());
  return { values, format: formatDay };
}

const daysSince = (iso: string) => Math.max(0, Math.floor((Date.now() - new Date(iso).getTime()) / 86_400_000));

export function VideoAnalytics({ postId }: { postId: string }) {
  const { navigate } = useRouter();
  const [tab, setTab] = useState<'all' | Platform>('all');
  const post = useQuery({ queryKey: keys.post(postId), queryFn: () => hub.post(postId) });
  const analytics = useQuery({ queryKey: keys.postAnalytics(postId), queryFn: () => hub.postAnalytics(postId) });
  const hasYouTube = (post.data?.targets ?? []).some((t) => t.channel.platform === 'youtube' && t.status === 'published');
  const youtube = useQuery({ queryKey: keys.postYouTube(postId), queryFn: () => hub.postYouTubeAnalytics(postId), enabled: hasYouTube, retry: false });

  const platforms = useMemo(() => PLATFORMS.filter((p) => (analytics.data?.targets ?? []).some((t) => t.channel.platform === p)), [analytics.data]);
  const perPlatform = useMemo(() => byPlatform(analytics.data), [analytics.data]);
  const shown = (analytics.data?.targets ?? []).filter((t) => tab === 'all' || t.channel.platform === tab);
  const totals = sumMetrics(shown.map((t) => t.latest));

  const breakdown = (key: MetricKey) =>
    tab === 'all' && platforms.length > 1
      ? platforms
          .map((p) => ({ p, v: perPlatform[p]?.[key] ?? 0 }))
          .sort((a, b) => b.v - a.v)
          .map(({ p, v }) => `${PLATFORM_ABBR[p]} ${formatCompact(v)}`)
          .join(' · ')
      : undefined;

  const series = shown.map((t) => ({
    key: t.target_id,
    name:
      (analytics.data?.targets.filter((x) => x.channel.platform === t.channel.platform).length ?? 0) > 1
        ? `${PLATFORM_LABEL[t.channel.platform]} · ${t.channel.display_name}`
        : PLATFORM_LABEL[t.channel.platform],
    color: PLATFORM_COLOR[t.channel.platform],
    data: [...t.series].sort((a, b) => a.at.localeCompare(b.at)).map((s) => ({ t: new Date(s.at).getTime(), views: s.views })),
  }));
  const hasSeries = series.some((s) => s.data.length > 0);
  // One row per snapshot time with a column per target, so all lines share one x axis.
  const rowsByTime = new Map<number, Record<string, number>>();
  for (const s of series)
    for (const d of s.data) {
      const row = rowsByTime.get(d.t) ?? { t: d.t };
      row[s.key] = d.views;
      rowsByTime.set(d.t, row);
    }
  const chartRows = [...rowsByTime.values()].sort((a, b) => (a.t ?? 0) - (b.t ?? 0));
  const ticks = timeTicks(chartRows[0]?.t, chartRows[chartRows.length - 1]?.t);

  if (post.isPending || analytics.isPending) return <Main><LoadingState label="Analytics werden geladen…" /></Main>;
  if (post.isError || analytics.isError)
    return (
      <Main>
        <Button variant="ghost" onClick={() => void navigate({ name: 'analytics' })}>
          <ArrowLeft />
          Zu Analytics
        </Button>
        <ErrorState error={post.error ?? analytics.error} onRetry={() => void Promise.all([post.refetch(), analytics.refetch()])} />
      </Main>
    );

  const p = post.data;
  const published = p.targets.map((t) => t.published_at).filter((x): x is string => !!x).sort()[0];
  const yt = perPlatform.youtube;
  const tt = perPlatform.tiktok;
  const ig = perPlatform.instagram;
  const trafficTotal = (youtube.data?.traffic_sources ?? []).reduce((s, x) => s + x.views, 0);
  const retention = youtube.data?.retention ?? [];
  const lastRetention = retention[retention.length - 1];
  const cards = [yt && (tab === 'all' || tab === 'youtube'), tt && (tab === 'all' || tab === 'tiktok'), ig && (tab === 'all' || tab === 'instagram')].filter(Boolean).length;
  const liveDays = published ? daysSince(published) : 0;

  return (
    <Main label="Video-Analytics" className="flex flex-col gap-4">
      <div className="flex items-start justify-between gap-4">
        <div className="flex min-w-0 items-start gap-3.5">
          <Button variant="ghost" size="icon" aria-label="Zurück zu Analytics" onClick={() => void navigate({ name: 'analytics' })}>
            <ArrowLeft />
          </Button>
          <PostThumb post={p} className="size-11 shrink-0" showMeta={false} />
          <div className="flex min-w-0 flex-col gap-1">
            <div className="flex min-w-0 items-center gap-2.5">
              <h1 className="truncate text-xl font-semibold" title={`Post-ID ${p.id}`}>
                {p.title || 'Ohne Titel'}
              </h1>
              <StatusBadge status={p.status}>
                {p.status === 'published' && published ? (liveDays === 0 ? 'Live seit heute' : `Live seit ${plural(liveDays, 'Tag', 'Tagen')}`) : undefined}
              </StatusBadge>
            </div>
            <div className="flex flex-wrap items-center gap-2 text-xs text-muted">
              {published && <span>veröffentlicht {formatDateTime(published)}</span>}
              {p.media && (
                <>
                  <span aria-hidden="true">·</span>
                  <span>{[formatDuration(p.media.duration_ms), aspectLabel(p.media.width, p.media.height)].filter((x) => x && x !== '–').join(' · ')}</span>
                </>
              )}
            </div>
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-2.5">
          {platforms.length > 1 && (
            <Segmented
              name="video-analytics-platform"
              label="Plattform"
              value={tab}
              onChange={setTab}
              options={[{ value: 'all' as const, label: 'Gesamt' }, ...platforms.map((pl) => ({ value: pl, label: <PlatformLabel platform={pl} /> }))]}
            />
          )}
          <Button onClick={() => void navigate({ name: 'composer', postId })}>Post öffnen</Button>
        </div>
      </div>

      {analytics.data.targets.length === 0 ? (
        <EmptyState icon={<ChartLine />} title="Noch keine Zahlen" description="Sobald der Post veröffentlicht ist, holt der Hub regelmäßig die Werte der Plattformen." />
      ) : (
        <>
          <div className="grid grid-cols-4 gap-3">
            {(
              [
                ['Aufrufe', 'views'],
                ['Likes', 'likes'],
                ['Kommentare', 'comments'],
                ['Geteilt', 'shares'],
              ] as const
            ).map(([label, key]) => (
              <KpiCard
                key={key}
                label={label}
                value={<span title={formatNumber(totals[key])}>{formatCompact(totals[key])}</span>}
                delta={<span className="text-muted">{breakdown(key)}</span>}
              />
            ))}
          </div>

          <Card>
            <CardHeader title="Aufrufe seit Veröffentlichung" meta="aufsummiert · aus den regelmäßigen Abrufen des Hubs" />
            <CardBody className="px-3.5 pt-2.5 pb-1.5">
              {!hasSeries ? (
                <p className="py-10 text-center text-xs text-muted">Noch keine Messwerte – der Hub ruft die Zahlen alle paar Stunden ab.</p>
              ) : (
                <div className="h-[240px]" role="img" aria-label={`Kumulierte Aufrufe: ${series.map((s) => `${s.name} ${formatCompact(s.data[s.data.length - 1]?.views ?? 0)}`).join(', ')}`}>
                  <ResponsiveContainer width="100%" height="100%">
                    <LineChart data={chartRows} margin={{ top: 8, right: 16, bottom: 0, left: 4 }}>
                      <CartesianGrid vertical={false} stroke="var(--line)" strokeDasharray="2 4" />
                      <XAxis
                        dataKey="t"
                        type="number"
                        scale="time"
                        domain={['dataMin', 'dataMax']}
                        ticks={ticks.values}
                        tickFormatter={ticks.format}
                        tick={axisTick}
                        tickLine={false}
                        axisLine={{ stroke: 'var(--line)' }}
                        minTickGap={32}
                      />
                      <YAxis tickFormatter={tickCompact} tick={axisTick} tickLine={false} axisLine={false} width={56} />
                      <Tooltip
                        contentStyle={tooltipStyle}
                        labelStyle={tooltipLabelStyle}
                        labelFormatter={(v) => formatDateTime(new Date(Number(v)))}
                        formatter={(v, name) => [valueInt(v), String(name)]}
                      />
                      <Legend wrapperStyle={{ fontSize: 12 }} />
                      {series.map((s) => (
                        <Line key={s.key} dataKey={s.key} name={s.name} connectNulls stroke={s.color} strokeWidth={2.5} dot={false} isAnimationActive={false} />
                      ))}
                    </LineChart>
                  </ResponsiveContainer>
                </div>
              )}
            </CardBody>
          </Card>

          {tab === 'all' && <CompareView postId={postId} durationMs={p.media?.duration_ms ?? null} />}
          {(tab === 'all' || tab === 'youtube') && <RetentionFrames post={p} />}

          <div className={cn('grid gap-4', cards >= 3 ? 'grid-cols-3' : cards === 2 ? 'grid-cols-2' : 'grid-cols-1')}>
            {yt && (tab === 'all' || tab === 'youtube') && (
              <Card>
                <CardHeader title={<PlatformLabel platform="youtube" />} actions={youtube.isError ? <Badge tone="warning">Details nicht abrufbar</Badge> : undefined} />
                <CardBody className="flex flex-col gap-3.5">
                  {youtube.isPending && hasYouTube && <p className="text-xs text-muted">Daten werden live von YouTube geladen…</p>}
                  {youtube.isError && <Notice tone="warning">{errorMessage(youtube.error)}</Notice>}
                  {retention.length > 1 && (
                    <div className="flex flex-col gap-1.5">
                      <span className="text-ui font-semibold">Zuschauerbindung</span>
                      <div className="h-[80px]" role="img" aria-label={`Zuschauerbindung fällt auf ${formatPercent(lastRetention?.watch_ratio ?? 0)} am Ende`}>
                        <ResponsiveContainer width="100%" height="100%">
                          <LineChart data={retention} margin={{ top: 4, right: 2, bottom: 0, left: 2 }}>
                            <XAxis dataKey="ratio" type="number" domain={[0, 1]} hide />
                            <YAxis domain={[0, 'auto']} hide />
                            <Tooltip
                              contentStyle={tooltipStyle}
                              labelStyle={tooltipLabelStyle}
                              labelFormatter={(v) => `bei ${formatPercent(Number(v))} der Länge`}
                              formatter={(v) => [formatPercent(Number(v)), 'schauen noch']}
                            />
                            <Line dataKey="watch_ratio" stroke="var(--yt)" strokeWidth={2} dot={false} isAnimationActive={false} />
                          </LineChart>
                        </ResponsiveContainer>
                      </div>
                      <span className="flex justify-between text-micro text-muted">
                        <span>0:00 · {formatPercent(retention[0]?.watch_ratio ?? 1)}</span>
                        <span>
                          {formatDuration(p.media?.duration_ms ?? null)} · {formatPercent(lastRetention?.watch_ratio ?? 0)}
                        </span>
                      </span>
                    </div>
                  )}
                  <div className="grid grid-cols-2 gap-3">
                    <Stat
                      label="Ø Wiedergabe"
                      value={yt.avg_view_duration_s === null ? '–' : formatDuration(yt.avg_view_duration_s * 1000)}
                      sub={yt.avg_view_duration_s !== null && p.media?.duration_ms ? formatPercent((yt.avg_view_duration_s * 1000) / p.media.duration_ms) : undefined}
                    />
                    <Stat label="Wiedergabezeit" value={yt.watch_time_minutes === null ? '–' : `${formatNumber(Math.round(yt.watch_time_minutes / 60))} h`} />
                    <Stat label="Aufrufe" value={formatNumber(yt.views)} />
                    <Stat label="Likes" value={formatNumber(yt.likes)} />
                  </div>
                  {trafficTotal > 0 && (
                    <div className="flex flex-col gap-[7px]">
                      <span className="text-ui font-semibold">Herkunft der Aufrufe</span>
                      {youtube.data!.traffic_sources
                        .slice()
                        .sort((a, b) => b.views - a.views)
                        .slice(0, 6)
                        .map((s) => {
                          const share = s.views / trafficTotal;
                          return (
                            <div key={s.source} className="flex items-center gap-2.5 text-xs">
                              <span className="w-[120px] truncate" title={YOUTUBE_TRAFFIC_SOURCES[s.source] ?? s.source}>
                                {YOUTUBE_TRAFFIC_SOURCES[s.source] ?? s.source}
                              </span>
                              <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-line" aria-hidden="true">
                                <span className="block h-full rounded-full bg-yt" style={{ width: `${share * 100}%` }} />
                              </div>
                              <span className="w-10 text-right font-mono text-muted">{formatPercent(share)}</span>
                            </div>
                          );
                        })}
                    </div>
                  )}
                </CardBody>
              </Card>
            )}
            {tt && (tab === 'all' || tab === 'tiktok') && (
              <Card>
                <CardHeader title={<PlatformLabel platform="tiktok" />} actions={<Badge tone="muted">nur Gesamtwerte</Badge>} />
                <CardBody className="flex flex-col gap-3.5">
                  <div className="grid grid-cols-2 gap-3">
                    <Stat label="Aufrufe" value={formatNumber(tt.views)} />
                    <Stat label="Likes" value={formatNumber(tt.likes)} />
                    <Stat label="Kommentare" value={formatNumber(tt.comments)} />
                    <Stat label="Geteilt" value={formatNumber(tt.shares)} />
                  </div>
                  <Notice>
                    TikTok meldet nur Gesamtzahlen. Den Verlauf oben berechnet der Hub aus seinen regelmäßigen Abrufen; Wiedergabedauer und Herkunft der Aufrufe gibt TikTok nicht heraus.
                  </Notice>
                </CardBody>
              </Card>
            )}
            {ig && (tab === 'all' || tab === 'instagram') && (
              <Card>
                <CardHeader title={<PlatformLabel platform="instagram" />} />
                <CardBody>
                  <div className="grid grid-cols-2 gap-3">
                    <Stat label="Aufrufe" value={formatNumber(ig.views)} />
                    <Stat label="Erreichte Konten" value={formatNumber(ig.reach)} />
                    <Stat label="Gespeichert" value={formatNumber(ig.saves)} />
                    <Stat label="Geteilt" value={formatNumber(ig.shares)} />
                    <Stat label="Ø Wiedergabe" value={ig.avg_view_duration_s === null ? '–' : formatDuration(ig.avg_view_duration_s * 1000)} />
                    <Stat label="Likes" value={formatNumber(ig.likes)} />
                  </div>
                </CardBody>
              </Card>
            )}
          </div>
        </>
      )}
    </Main>
  );
}
