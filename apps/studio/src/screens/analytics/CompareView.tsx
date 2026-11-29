/** "Ein Video, drei Plattformen": the targets of one post side by side, from the Hub's stored snapshots. */
import { formatAbsolute, formatCompact, formatNumber, formatRelative } from '@fanout/ui/format';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { Badge } from '@fanout/ui/components/badge';
import { useQuery } from '@tanstack/react-query';
import { openUrl } from '@tauri-apps/plugin-opener';
import { ExternalLink } from 'lucide-react';
import { Bar, BarChart, Cell, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts';
import { axisTick, PLATFORM_COLOR, tooltipLabelStyle, tooltipStyle } from '../../components/charts';
import { ChannelLabel } from '../../components/ui';
import { TARGET_STATUS } from '../../lib/constants';
import { formatDuration, formatPercent } from '../../lib/format';
import { community, communityKeys, type CompareRow } from '../../lib/hub/community';

const dash = (v: number | null | undefined, f: (n: number) => string = formatNumber) => (v === null || v === undefined ? '–' : f(v));

function MiniBars({ rows, value, label, format }: { rows: CompareRow[]; value: (r: CompareRow) => number | null; label: string; format: (n: number) => string }) {
  const data = rows.map((r) => ({ name: r.channel.display_name, platform: r.channel.platform, v: value(r) ?? 0 }));
  if (data.every((d) => d.v === 0)) return null;
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <span className="text-xs font-semibold">{label}</span>
      <div className="h-[110px]" role="img" aria-label={`${label}: ${data.map((d) => `${d.name} ${format(d.v)}`).join(', ')}`}>
        <ResponsiveContainer width="100%" height="100%">
          <BarChart data={data} margin={{ top: 4, right: 4, bottom: 0, left: 0 }}>
            <XAxis dataKey="name" tick={axisTick} tickLine={false} axisLine={{ stroke: 'var(--line)' }} interval={0} tickFormatter={(v: string) => (v.length > 12 ? `${v.slice(0, 11)}…` : v)} />
            <YAxis tick={axisTick} tickLine={false} axisLine={false} width={44} tickFormatter={(v: number) => format(v)} />
            <Tooltip contentStyle={tooltipStyle} labelStyle={tooltipLabelStyle} formatter={(v) => [format(Number(v)), label]} cursor={{ fill: 'var(--surface-raised)' }} />
            <Bar dataKey="v" isAnimationActive={false} radius={[3, 3, 0, 0]}>
              {data.map((d) => (
                <Cell key={d.name} fill={PLATFORM_COLOR[d.platform]} />
              ))}
            </Bar>
          </BarChart>
        </ResponsiveContainer>
      </div>
    </div>
  );
}

export function CompareView({ postId, durationMs }: { postId: string; durationMs: number | null }) {
  const compare = useQuery({ queryKey: communityKeys.compare(postId), queryFn: () => community.compare(postId), retry: false });
  const rows = compare.data ?? [];
  if (compare.isError || rows.length < 2) return null;

  return (
    <Card>
      <CardHeader title="Ein Video, drei Plattformen" meta="gleiche Zahlen nebeneinander · aus den Abrufen des Hubs" />
      <CardBody className="flex flex-col gap-4">
        <div className="grid gap-3" style={{ gridTemplateColumns: `repeat(${Math.min(rows.length, 4)}, minmax(0, 1fr))` }}>
          {rows.map((r) => {
            const s = TARGET_STATUS[r.status];
            const stats: [string, string, string?][] = [
              ['Aufrufe', dash(r.views, formatCompact), r.views !== null ? formatNumber(r.views) : undefined],
              ['in den ersten 24 h', dash(r.views_24h, formatCompact)],
              ['Interaktionsrate', dash(r.engagement_rate, (n) => formatPercent(n, 1)), r.engagement !== null ? `${formatNumber(r.engagement)} Likes, Kommentare, Teilen und Speichern` : undefined],
              ['Ø angesehen', dash(r.avg_view_ratio, (n) => formatPercent(n)), r.avg_view_duration_s !== null ? `Ø ${formatDuration(r.avg_view_duration_s * 1000)} von ${formatDuration(durationMs)}` : undefined],
              ['Likes', dash(r.likes, formatCompact)],
              ['Kommentare', dash(r.comments, formatCompact)],
              ['Geteilt', dash(r.shares, formatCompact)],
              ['Gespeichert', dash(r.saves, formatCompact)],
              ['Erreichte Konten', dash(r.reach, formatCompact)],
              ['Neue Follower', dash(r.follower_gain, (n) => `${n >= 0 ? '+' : ''}${formatCompact(n)}`), 'Für den ganzen Kanal seit Veröffentlichung – nicht nur durch diesen Post.'],
            ];
            return (
              <div key={r.target_id} className="flex min-w-0 flex-col gap-2.5 rounded-md border border-line p-3" style={{ borderTop: `3px solid ${PLATFORM_COLOR[r.channel.platform]}` }}>
                <div className="flex min-w-0 items-center gap-2">
                  <ChannelLabel channel={r.channel} bold className="min-w-0 text-sm" />
                  <Badge tone={s.tone} className="ml-auto">
                    {s.label}
                  </Badge>
                </div>
                <span className="text-micro text-muted">
                  {r.published_at ? <span title={formatAbsolute(r.published_at)}>live {formatRelative(r.published_at)}</span> : 'noch nicht live'}
                  {r.snapshot_at && <span title={formatAbsolute(r.snapshot_at)}> · Stand {formatRelative(r.snapshot_at)}</span>}
                </span>
                <dl className="m-0 grid grid-cols-2 gap-x-3 gap-y-2">
                  {stats.map(([k, v, title]) => (
                    <div key={k} className="flex min-w-0 flex-col" title={title}>
                      <dt className="truncate text-micro text-muted">{k}</dt>
                      <dd className="m-0 font-mono text-sm font-semibold">{v}</dd>
                    </div>
                  ))}
                </dl>
                {r.remote_url && (
                  <Button variant="link" size="sm" className="self-start px-0" onClick={() => void openUrl(r.remote_url!)}>
                    <ExternalLink />
                    Auf der Plattform öffnen
                  </Button>
                )}
              </div>
            );
          })}
        </div>
        <div className="grid grid-cols-3 gap-4">
          <MiniBars rows={rows} label="Aufrufe" value={(r) => r.views} format={formatCompact} />
          <MiniBars rows={rows} label="Aufrufe in 24 h" value={(r) => r.views_24h} format={formatCompact} />
          <MiniBars rows={rows} label="Interaktionsrate" value={(r) => r.engagement_rate} format={(n) => formatPercent(n, 1)} />
        </div>
      </CardBody>
    </Card>
  );
}
