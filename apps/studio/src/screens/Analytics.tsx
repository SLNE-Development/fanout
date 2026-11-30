import { RelativeTime } from '@fanout/ui/components/time';
import { formatCompact, formatDate, formatNumber } from '@fanout/ui/format';
import { Notice } from '@fanout/ui/components/notice';
import { ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { EmptyState, PLATFORM_LABEL, SectionLabel } from '@fanout/ui/components/misc';
import { Table, Td, Th } from '@fanout/ui/components/table';
import { useQuery } from '@tanstack/react-query';
import { save } from '@tauri-apps/plugin-dialog';
import { ChartLine, Download } from 'lucide-react';
import { useMemo, useState } from 'react';
import { Bar, BarChart, CartesianGrid, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts';
import { axisTick, PLATFORM_COLOR, tickCompact, tooltipLabelStyle, tooltipStyle, valueInt } from '../components/charts';
import { Main, Sidebar } from '../components/Shell';
import { ChannelLabel, Delta, KpiCard, NavRow, PanelHeader, PlatformIcon, PlatformLabel, Refreshing } from '../components/ui';
import { formatDuration, formatPercent, formatSigned, isoDate } from '../lib/format';
import { files, hub, PLATFORMS } from '../lib/hub';
import { canAnywhere } from '../lib/permissions';
import { keys } from '../lib/query';
import { useRouter } from '../lib/router';
import { useSession } from '../lib/session';
import { useToast } from '@fanout/ui/components/toast';

const PERIODS = [7, 28, 90] as const;
type Period = (typeof PERIODS)[number];
/** How often the Hub collects new numbers (hub/src/scheduler.rs METRICS_EVERY). */
const SYNC_HOURS = 6;

function range(days: number): { from: string; to: string } {
  const to = new Date();
  const from = new Date();
  from.setDate(to.getDate() - (days - 1));
  return { from: isoDate(from), to: isoDate(to) };
}

/**
 * Interactions as used everywhere on this screen (KPI and table): likes, comments and shares. Saves only exist
 * on Instagram and are not part of the per-platform numbers, so they are left out for one consistent formula.
 */
const interactions = (m: { likes: number; comments: number; shares: number }) => m.likes + m.comments + m.shares;
const INTERACTIONS_TITLE = 'Likes, Kommentare und geteilte Beiträge';
/** Interaction rate: interactions per view; "–" when there are no views to divide by. */
const rate = (m: { views: number; likes: number; comments: number; shares: number }) => (m.views > 0 ? interactions(m) / m.views : null);

function shortDate(iso: string): string {
  const [, m, d] = iso.split('-');
  return `${d}.${m}.`;
}

/** Compact number with the exact value as tooltip. */
function Num({ value }: { value: number | null | undefined }) {
  return <span title={value === null || value === undefined ? undefined : formatNumber(value)}>{formatCompact(value)}</span>;
}

export function Analytics() {
  const { me } = useSession();
  const { navigate } = useRouter();
  const { toast, fail } = useToast();
  const [days, setDays] = useState<Period>(28);
  const [hidden, setHidden] = useState<Set<string>>(new Set());
  const [exporting, setExporting] = useState(false);
  const { from, to } = range(days);

  const channels = useQuery({ queryKey: keys.channels, queryFn: hub.channels });
  const selected = (channels.data ?? []).filter((c) => !hidden.has(c.id)).map((c) => c.id);
  const channelFilter = hidden.size > 0 ? selected : undefined;
  const overview = useQuery({
    queryKey: keys.overview({ from, to, channels: channelFilter }),
    queryFn: () => hub.analyticsOverview({ from, to, channel_id: channelFilter }),
    enabled: !channelFilter || channelFilter.length > 0,
  });

  const data = overview.data;
  const platformTotals = useMemo(() => {
    const totals = { youtube: 0, tiktok: 0, instagram: 0 };
    for (const d of data?.daily ?? []) {
      totals.youtube += d.youtube;
      totals.tiktok += d.tiktok;
      totals.instagram += d.instagram;
    }
    return totals;
  }, [data]);
  const followerDelta = data?.by_platform.reduce<number | null>((sum, p) => (p.follower_delta === null ? sum : (sum ?? 0) + p.follower_delta), null) ?? null;
  const watchHours = data?.totals.watch_time_minutes != null ? data.totals.watch_time_minutes / 60 : null;
  const prevWatchHours = data?.previous_totals.watch_time_minutes != null ? data.previous_totals.watch_time_minutes / 60 : null;
  const canExport = canAnywhere(me, 'analytics.export');
  const neverSynced = !!data && data.last_sync_at === null;
  const shownPlatforms = PLATFORMS.filter((p) => (data?.by_platform ?? []).some((b) => b.platform === p));
  const singlePlatform = shownPlatforms.length <= 1;

  const exportCsv = async () => {
    const target = await save({ defaultPath: `fanout-analytics_${from}_${to}.csv`, filters: [{ name: 'CSV', extensions: ['csv'] }] });
    if (!target) return;
    setExporting(true);
    try {
      await files.saveDownload(hub.analyticsExportPath(from, to, channelFilter), target);
      toast({ tone: 'success', title: 'CSV exportiert', description: target });
    } catch (err) {
      fail('Export fehlgeschlagen', err);
    } finally {
      setExporting(false);
    }
  };

  return (
    <>
      <Sidebar collapseKey="analytics" label="Filter">
        <PanelHeader title="Filter" />
        <SectionLabel className="pt-1">Zeitraum</SectionLabel>
        <nav aria-label="Zeitraum" className="flex flex-col gap-0.5 px-2">
          {PERIODS.map((p) => (
            <NavRow key={p} active={days === p} onClick={() => setDays(p)}>
              Letzte {p} Tage
            </NavRow>
          ))}
        </nav>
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
        <div className="flex-1" />
        <div className="m-2.5">
          <Notice className="text-micro">
            Der Hub holt alle {SYNC_HOURS} Stunden neue Zahlen. Zuletzt: <b>{data ? <RelativeTime value={data.last_sync_at} fallback="noch nie" /> : '…'}</b>
          </Notice>
        </div>
      </Sidebar>

      <Main label="Analytics" className="flex flex-col gap-4">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <h1 className="text-xl font-semibold">Analytics</h1>
            <span className="text-muted">
              {formatDate(from)}–{formatDate(to)}
            </span>
          </div>
          {canExport && (
            <Button onClick={() => void exportCsv()} disabled={exporting} title={channelFilter ? 'Exportiert nur die ausgewählten Kanäle' : undefined}>
              {exporting ? <Spinner /> : <Download />}
              CSV exportieren
            </Button>
          )}
        </div>

        {channelFilter?.length === 0 ? (
          <EmptyState icon={<ChartLine />} title="Kein Kanal ausgewählt" description="Wähle links mindestens einen Kanal." />
        ) : overview.isPending ? (
          <LoadingState label="Zahlen werden geladen…" />
        ) : overview.isError && !data ? (
          <ErrorState error={overview.error} onRetry={() => void overview.refetch()} title="Analytics konnten nicht geladen werden" />
        ) : neverSynced ? (
          <EmptyState
            icon={<ChartLine />}
            title="Noch keine Daten"
            description={`Der Hub holt alle ${SYNC_HOURS} Stunden Zahlen von den Plattformen – bisher wurde noch nichts abgerufen. Die ersten Werte erscheinen nach dem nächsten Abruf.`}
          />
        ) : (
          data && (
            <Refreshing active={overview.isPlaceholderData} className="flex flex-col gap-4">
              <div className="grid grid-cols-4 gap-3">
                <KpiCard label="Aufrufe" value={<Num value={data.totals.views} />} delta={<Delta current={data.totals.views} previous={data.previous_totals.views} />} />
                <KpiCard
                  label="Wiedergabezeit"
                  title="Nur YouTube und Instagram melden die Wiedergabezeit."
                  value={watchHours === null ? '–' : `${formatCompact(Math.round(watchHours))} h`}
                  delta={watchHours === null ? <span className="text-muted">nur YouTube und Instagram</span> : <Delta current={watchHours} previous={prevWatchHours} />}
                />
                <KpiCard
                  label="Interaktionen"
                  title={INTERACTIONS_TITLE}
                  value={
                    <>
                      <Num value={interactions(data.totals)} />
                      {rate(data.totals) !== null && <span className="ml-2 text-xs font-normal text-muted">{formatPercent(rate(data.totals), 1)} Interaktionsrate</span>}
                    </>
                  }
                  delta={<Delta current={interactions(data.totals)} previous={interactions(data.previous_totals)} />}
                />
                <KpiCard
                  label="Neue Follower"
                  value={followerDelta === null ? '–' : formatSigned(followerDelta)}
                  delta={<span className="text-muted">{followerDelta === null ? 'von den Plattformen nicht gemeldet' : 'Summe aller Kanäle im Zeitraum'}</span>}
                />
              </div>

              <Card>
                <CardHeader
                  title="Aufrufe pro Tag"
                  actions={
                    <div className="flex items-center gap-4 text-xs">
                      {PLATFORMS.map((p) => (
                        <span key={p} className="flex items-center gap-1.5">
                          <PlatformLabel platform={p} />
                          <span className="font-mono text-muted">
                            <Num value={platformTotals[p]} />
                          </span>
                        </span>
                      ))}
                    </div>
                  }
                />
                <CardBody className="px-3.5 pt-2.5 pb-1.5">
                  {data.daily.length === 0 ? (
                    <p className="py-10 text-center text-xs text-muted">Für diesen Zeitraum liegen noch keine Tageswerte vor.</p>
                  ) : (
                    <div className="h-[240px]" role="img" aria-label={`Gestapelte Balken: Aufrufe pro Tag nach Plattform, ${formatDate(from)} bis ${formatDate(to)}`}>
                      <ResponsiveContainer width="100%" height="100%">
                        <BarChart data={data.daily} margin={{ top: 8, right: 4, bottom: 0, left: 4 }}>
                          <CartesianGrid vertical={false} stroke="var(--line)" strokeDasharray="2 4" />
                          <XAxis dataKey="date" tickFormatter={shortDate} tick={axisTick} tickLine={false} axisLine={{ stroke: 'var(--line)' }} minTickGap={24} />
                          <YAxis tickFormatter={tickCompact} tick={axisTick} tickLine={false} axisLine={false} width={56} />
                          <Tooltip
                            cursor={{ fill: 'var(--accent-soft)' }}
                            contentStyle={tooltipStyle}
                            labelStyle={tooltipLabelStyle}
                            labelFormatter={(l) => formatDate(String(l))}
                            formatter={(v, name) => [valueInt(v), PLATFORM_LABEL[name as keyof typeof PLATFORM_LABEL] ?? String(name)]}
                          />
                          {(['tiktok', 'youtube', 'instagram'] as const).map((p) => (
                            <Bar key={p} dataKey={p} stackId="views" fill={PLATFORM_COLOR[p]} maxBarSize={28} isAnimationActive={false} />
                          ))}
                        </BarChart>
                      </ResponsiveContainer>
                    </div>
                  )}
                </CardBody>
              </Card>

              <div className={singlePlatform ? 'grid grid-cols-1 gap-4' : 'grid grid-cols-[minmax(0,1fr)_minmax(0,1.15fr)] gap-4'}>
                {!singlePlatform && (
                  <Card className="overflow-hidden">
                    <CardHeader title="Nach Plattform" />
                    <Table className="border-t border-line">
                      <thead>
                        <tr>
                          <Th>Plattform</Th>
                          <Th className="text-right">Aufrufe</Th>
                          <Th className="text-right" title={`${INTERACTIONS_TITLE} je Aufruf`}>
                            Interaktionsrate
                          </Th>
                          <Th className="text-right">Follower</Th>
                        </tr>
                      </thead>
                      <tbody>
                        {data.by_platform.map((p) => (
                          <tr key={p.platform}>
                            <Td>
                              <PlatformLabel platform={p.platform} />
                            </Td>
                            <Td className="text-right font-mono">
                              <Num value={p.views} />
                            </Td>
                            <Td className="text-right font-mono">{formatPercent(rate(p), 1)}</Td>
                            <Td className={`text-right font-mono ${p.follower_delta !== null && p.follower_delta < 0 ? 'text-danger' : 'text-success'}`}>
                              {p.follower_delta === null ? <span className="text-muted">–</span> : formatSigned(p.follower_delta)}
                            </Td>
                          </tr>
                        ))}
                      </tbody>
                    </Table>
                  </Card>
                )}
                <Card className="overflow-hidden">
                  <CardHeader title="Top-Videos" />
                  <Table className="border-t border-line">
                    <thead>
                      <tr>
                        <Th>Video</Th>
                        <Th>Plattformen</Th>
                        <Th className="text-right">Aufrufe</Th>
                        <Th className="text-right">Ø Wiedergabe</Th>
                      </tr>
                    </thead>
                    <tbody>
                      {data.top_posts.map((p) => (
                        <tr key={p.post_id}>
                          <Td className="max-w-0 w-1/2">
                            <button
                              type="button"
                              onClick={() => void navigate({ name: 'video-analytics', postId: p.post_id })}
                              className="block max-w-full cursor-pointer truncate border-0 bg-transparent p-0 text-left text-text hover:text-primary hover:underline"
                            >
                              {p.title || 'Ohne Titel'}
                            </button>
                          </Td>
                          <Td>
                            <span className="flex gap-1.5">
                              {p.platforms.map((pl) => (
                                <PlatformIcon key={pl} platform={pl} label />
                              ))}
                            </span>
                          </Td>
                          <Td className="text-right font-mono">
                            <Num value={p.views} />
                          </Td>
                          <Td className="text-right font-mono">{p.avg_view_duration_s === null ? '–' : formatDuration(p.avg_view_duration_s * 1000)}</Td>
                        </tr>
                      ))}
                      {data.top_posts.length === 0 && (
                        <tr>
                          <Td colSpan={4} className="text-center text-muted">
                            Noch keine veröffentlichten Videos im Zeitraum
                          </Td>
                        </tr>
                      )}
                    </tbody>
                  </Table>
                </Card>
              </div>
            </Refreshing>
          )
        )}
      </Main>
    </>
  );
}
