import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { EmptyState, PLATFORM_LABEL, PlatformDot } from '@fanout/ui/components/misc';
import { Table, Td, Th } from '@fanout/ui/components/table';
import { useQuery } from '@tanstack/react-query';
import { save } from '@tauri-apps/plugin-dialog';
import { ChartLine, Download, LoaderCircle } from 'lucide-react';
import { useMemo, useState } from 'react';
import { Bar, BarChart, CartesianGrid, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts';
import { axisTick, PLATFORM_COLOR, tickCompact, tooltipLabelStyle, tooltipStyle, valueInt } from '../components/charts';
import { Main, SideLabel, Sidebar } from '../components/Shell';
import { Delta, ErrorState, KpiCard, LoadingState, NavRow, Note, PanelHeader } from '../components/ui';
import { formatAgo, formatCompact, formatDate, formatDuration, formatPercent, formatSigned, isoDate } from '../lib/format';
import { files, hub, PLATFORMS, type Metrics } from '../lib/hub';
import { canAnywhere } from '../lib/permissions';
import { keys } from '../lib/query';
import { useRouter } from '../lib/router';
import { useSession } from '../lib/session';
import { useToast } from '../lib/toast';

const PERIODS = [7, 28, 90] as const;
type Period = (typeof PERIODS)[number];

function range(days: number): { from: string; to: string } {
  const to = new Date();
  const from = new Date();
  from.setDate(to.getDate() - (days - 1));
  return { from: isoDate(from), to: isoDate(to) };
}

const interactions = (m: Metrics) => m.likes + m.comments + m.shares + (m.saves ?? 0);

function shortDate(iso: string): string {
  const [, m, d] = iso.split('-');
  return `${d}.${m}.`;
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
  const watchHours = data?.totals.watch_time_minutes !== null && data?.totals.watch_time_minutes !== undefined ? data.totals.watch_time_minutes / 60 : null;
  const prevWatchHours = data?.previous_totals.watch_time_minutes != null ? data.previous_totals.watch_time_minutes / 60 : null;
  const canExport = canAnywhere(me, 'analytics.export');

  const exportCsv = async () => {
    const target = await save({ defaultPath: `fanout-analytics_${from}_${to}.csv`, filters: [{ name: 'CSV', extensions: ['csv'] }] });
    if (!target) return;
    setExporting(true);
    try {
      await files.saveDownload(hub.analyticsExportPath(from, to), target);
      toast({ tone: 'success', title: 'CSV exportiert', description: target });
    } catch (err) {
      fail('Export fehlgeschlagen', err);
    } finally {
      setExporting(false);
    }
  };

  return (
    <>
      <Sidebar label="Filter" width={230} collapseKey="analytics">
        <PanelHeader title="Filter" />
        <SideLabel className="pt-1">Zeitraum</SideLabel>
        <nav aria-label="Zeitraum" className="flex flex-col gap-0.5 px-2">
          {PERIODS.map((p) => (
            <NavRow key={p} active={days === p} onClick={() => setDays(p)}>
              Letzte {p} Tage
            </NavRow>
          ))}
        </nav>
        <SideLabel>Kanäle</SideLabel>
        <div className="flex flex-col gap-2 px-3">
          {channels.isPending && <p className="text-xs text-muted">Lädt…</p>}
          {channels.data?.map((c) => (
            <label key={c.id} className="flex cursor-pointer items-center gap-2 text-xs">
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
              <PlatformDot platform={c.platform} label={c.display_name} />
            </label>
          ))}
          {channels.data?.length === 0 && <p className="text-xs text-muted">Keine Kanäle verbunden.</p>}
        </div>
        <div className="flex-1" />
        <div className="m-2.5">
          <Note className="text-[11.5px]">
            Der Hub holt regelmäßig neue Zahlen. Zuletzt: <b>{data ? formatAgo(data.last_sync_at) : '…'}</b>
          </Note>
        </div>
      </Sidebar>

      <Main label="Analytics" className="flex flex-col gap-4 px-6">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <h1 className="text-xl font-semibold">Analytics</h1>
            <span className="text-muted">
              {formatDate(from)}–{formatDate(to)}
            </span>
            {overview.isFetching && !overview.isPending && <LoaderCircle aria-label="Aktualisiere" className="size-4 animate-spin text-muted" />}
          </div>
          {canExport && (
            <Button onClick={() => void exportCsv()} disabled={exporting}>
              {exporting ? <LoaderCircle className="animate-spin" /> : <Download />}
              CSV exportieren
            </Button>
          )}
        </div>

        {channelFilter?.length === 0 ? (
          <EmptyState icon={<ChartLine />} title="Kein Kanal ausgewählt" description="Wähle links mindestens einen Kanal." />
        ) : overview.isPending ? (
          <LoadingState label="Zahlen werden geladen…" />
        ) : overview.isError ? (
          <ErrorState error={overview.error} onRetry={() => void overview.refetch()} title="Analytics konnten nicht geladen werden" />
        ) : (
          data && (
            <>
              <div className="grid grid-cols-4 gap-3">
                <KpiCard label="Aufrufe" value={formatCompact(data.totals.views)} delta={<Delta current={data.totals.views} previous={data.previous_totals.views} />} />
                <KpiCard
                  label="Wiedergabezeit"
                  value={watchHours === null ? '–' : `${formatCompact(Math.round(watchHours))} h`}
                  delta={watchHours === null ? <span className="text-muted">nur YouTube und Instagram</span> : <Delta current={watchHours} previous={prevWatchHours} />}
                />
                <KpiCard
                  label="Interaktionen"
                  value={formatCompact(interactions(data.totals))}
                  delta={<Delta current={interactions(data.totals)} previous={interactions(data.previous_totals)} suffix="· Likes, Kommentare, Shares, Saves" />}
                />
                <KpiCard
                  label="Neue Follower"
                  value={followerDelta === null ? '–' : formatSigned(followerDelta)}
                  delta={<span className="text-muted">Summe aller Kanäle im Zeitraum</span>}
                />
              </div>

              <Card>
                <CardHeader
                  title="Aufrufe pro Tag"
                  actions={
                    <div className="flex items-center gap-4 text-xs">
                      {PLATFORMS.map((p) => (
                        <span key={p} className="flex items-center gap-1.5">
                          <PlatformDot platform={p} />
                          <span className="font-mono text-muted">{formatCompact(platformTotals[p])}</span>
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

              <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,1.15fr)] gap-4">
                <Card className="overflow-hidden">
                  <CardHeader title="Nach Plattform" />
                  <Table className="border-t border-line">
                    <thead>
                      <tr>
                        <Th>Plattform</Th>
                        <Th className="text-right">Aufrufe</Th>
                        <Th className="text-right">Interaktion</Th>
                        <Th className="text-right">Follower</Th>
                      </tr>
                    </thead>
                    <tbody>
                      {data.by_platform.map((p) => (
                        <tr key={p.platform}>
                          <Td>
                            <PlatformDot platform={p.platform} />
                          </Td>
                          <Td className="text-right font-mono">{formatCompact(p.views)}</Td>
                          <Td className="text-right font-mono">{p.views > 0 ? formatPercent((p.likes + p.comments + p.shares) / p.views, 1) : '–'}</Td>
                          <Td className={`text-right font-mono ${p.follower_delta !== null && p.follower_delta < 0 ? 'text-danger' : 'text-success'}`}>
                            {p.follower_delta === null ? <span className="text-muted">–</span> : formatSigned(p.follower_delta)}
                          </Td>
                        </tr>
                      ))}
                      {data.by_platform.length === 0 && (
                        <tr>
                          <Td colSpan={4} className="text-center text-muted">
                            Keine Daten
                          </Td>
                        </tr>
                      )}
                    </tbody>
                  </Table>
                </Card>
                <Card className="overflow-hidden">
                  <CardHeader title="Top-Videos" />
                  <Table className="border-t border-line">
                    <thead>
                      <tr>
                        <Th>Video</Th>
                        <Th>Kanäle</Th>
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
                            <span className="flex gap-1">
                              {p.platforms.map((pl) => (
                                <PlatformDot key={pl} platform={pl} label={false} />
                              ))}
                            </span>
                          </Td>
                          <Td className="text-right font-mono">{formatCompact(p.views)}</Td>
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
            </>
          )
        )}
      </Main>
    </>
  );
}
