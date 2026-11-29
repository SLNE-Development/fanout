/**
 * "Abbruchstellen mit Bild": the YouTube audience retention curve with the video frames at the steepest drops,
 * so you see what was on screen when viewers left. Frames come from the original file on this computer when it is
 * known, otherwise from the Hub's copy (downloaded on request) – until then the post's cover stands in.
 */
import { formatBytes } from '@fanout/ui/format';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { Notice } from '@fanout/ui/components/notice';
import { Spinner } from '@fanout/ui/components/state';
import { convertFileSrc } from '@tauri-apps/api/core';
import { useQuery } from '@tanstack/react-query';
import { ImageDown } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { CartesianGrid, Line, LineChart, ReferenceDot, ReferenceLine, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts';
import { axisTick, tooltipLabelStyle, tooltipStyle } from '../../components/charts';
import { usePostCover } from '../../components/PostThumb';
import { media as engineMedia } from '../../lib/engine';
import { errorMessage, type Post, type Target } from '../../lib/hub';
import { community, communityKeys, type Retention } from '../../lib/hub/community';
import { formatPercent, formatTimecode } from '../../lib/format';
import { captureFrames, localMediaPath, mediaPlaybackSrc } from '../../lib/media';

const DROPS = 4;

type Drop = { at_ms: number; from: number; to: number; loss: number };

/**
 * The steepest falls of the curve (ignoring the first 3 % where everyone skims), at least 5 % of the length apart and
 * at least a quarter as steep as the steepest one.
 */
export function biggestDrops(r: Retention, count = DROPS): Drop[] {
  const pts = r.points.filter((p) => p.at_ms !== null).sort((a, b) => a.ratio - b.ratio);
  const drops: Drop[] = [];
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1]!;
    const b = pts[i]!;
    if (b.ratio < 0.03) continue;
    const loss = a.audience_watch_ratio - b.audience_watch_ratio;
    if (loss > 0) drops.push({ at_ms: b.at_ms!, from: a.audience_watch_ratio, to: b.audience_watch_ratio, loss });
  }
  drops.sort((x, y) => y.loss - x.loss);
  // A curve that only slopes down evenly has no real drop-off: keep falls of at least a quarter of the steepest one
  // instead of filling the slots with the even decline right after the start.
  const minLoss = (drops[0]?.loss ?? 0) / 4;
  const minGap = (r.duration_ms ?? 0) * 0.05;
  const picked: Drop[] = [];
  for (const d of drops) {
    if (picked.length >= count || d.loss < minLoss) break;
    if (picked.every((p) => Math.abs(p.at_ms - d.at_ms) >= minGap)) picked.push(d);
  }
  return picked.sort((a, b) => a.at_ms - b.at_ms);
}

function useFrames(post: Post, times: number[]) {
  const [urls, setUrls] = useState<(string | null)[]>([]);
  const [source, setSource] = useState<'local' | 'hub' | null>(null);
  const [loadingHub, setLoadingHub] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const local = post.media ? localMediaPath(post.media.id) : null;
  const key = times.join(',');

  useEffect(() => {
    if (!local || times.length === 0) return;
    let current = true;
    engineMedia
      .frames(local, times, 'trusted', 320)
      .then((res) => {
        if (!current) return;
        setUrls(res.map((p) => (p ? convertFileSrc(p) : null)));
        setSource('local');
      })
      .catch(() => undefined);
    return () => {
      current = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [local, key]);

  const loadFromHub = async () => {
    if (!post.media) return;
    setLoadingHub(true);
    setError(null);
    try {
      const src = await mediaPlaybackSrc(post.media);
      setUrls(await captureFrames(src, times, 320));
      setSource('hub');
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setLoadingHub(false);
    }
  };

  return { urls, source, loadFromHub, loadingHub, error };
}

function RetentionCard({ post, target }: { post: Post; target: Target }) {
  const retention = useQuery({ queryKey: communityKeys.retention(target.id), queryFn: () => community.retention(target.id), retry: false });
  const data = retention.data;
  const drops = useMemo(() => (data ? biggestDrops(data) : []), [data]);
  const frames = useFrames(post, drops.map((d) => d.at_ms));
  const cover = usePostCover(post);
  const duration = data?.duration_ms ?? post.media?.duration_ms ?? null;
  const rows = (data?.points ?? []).filter((p) => p.at_ms !== null).map((p) => ({ t: p.at_ms!, v: p.audience_watch_ratio }));

  return (
    <Card>
      <CardHeader title="Abbruchstellen mit Bild" meta={`${target.channel.display_name} · wie viele bei welcher Stelle noch zuschauen`} />
      <CardBody className="flex flex-col gap-3">
        {retention.isPending && <p className="text-xs text-muted">Daten werden live von YouTube geladen…</p>}
        {retention.isError && <Notice tone="warning">{errorMessage(retention.error)}</Notice>}
        {data && rows.length < 2 && <p className="text-xs text-muted">YouTube hat noch keine Bindungsdaten – sie kommen meist ein bis zwei Tage nach dem Start.</p>}
        {rows.length >= 2 && (
          <>
            <div className="h-[200px]" role="img" aria-label={`Zuschauerbindung; größte Abbrüche bei ${drops.map((d) => formatTimecode(d.at_ms)).join(', ')}`}>
              <ResponsiveContainer width="100%" height="100%">
                <LineChart data={rows} margin={{ top: 8, right: 12, bottom: 0, left: 0 }}>
                  <CartesianGrid vertical={false} stroke="var(--line)" strokeDasharray="2 4" />
                  <XAxis dataKey="t" type="number" domain={[0, duration ?? 'dataMax']} tickFormatter={(v: number) => formatTimecode(v)} tick={axisTick} tickLine={false} axisLine={{ stroke: 'var(--line)' }} />
                  <YAxis domain={[0, 'auto']} tickFormatter={(v: number) => formatPercent(v)} tick={axisTick} tickLine={false} axisLine={false} width={44} />
                  <Tooltip
                    contentStyle={tooltipStyle}
                    labelStyle={tooltipLabelStyle}
                    labelFormatter={(v) => `bei ${formatTimecode(Number(v))}`}
                    formatter={(v) => [formatPercent(Number(v)), 'schauen noch']}
                  />
                  {drops.map((d, i) => (
                    <ReferenceLine key={d.at_ms} x={d.at_ms} stroke="var(--danger)" strokeDasharray="3 3" label={{ value: String(i + 1), position: 'top', fill: 'var(--danger)', fontSize: 11 }} />
                  ))}
                  {drops.map((d) => (
                    <ReferenceDot key={`dot-${d.at_ms}`} x={d.at_ms} y={d.to} r={3} fill="var(--danger)" stroke="none" />
                  ))}
                  <Line dataKey="v" stroke="var(--yt)" strokeWidth={2} dot={false} isAnimationActive={false} />
                </LineChart>
              </ResponsiveContainer>
            </div>
            {drops.length > 0 && (
              <div className="grid gap-3" style={{ gridTemplateColumns: `repeat(${drops.length}, minmax(0, 1fr))` }}>
                {drops.map((d, i) => {
                  const url = frames.urls[i] ?? null;
                  return (
                    <figure key={d.at_ms} className="m-0 flex min-w-0 flex-col gap-1">
                      <div className="relative aspect-video overflow-hidden rounded-sm border border-line bg-surface-sunken">
                        {url ? (
                          <img src={url} alt={`Bild bei ${formatTimecode(d.at_ms)}`} className="size-full object-cover" />
                        ) : cover ? (
                          <img src={cover} alt="" className="size-full object-cover opacity-40" title="Platzhalter: Cover des Posts" />
                        ) : null}
                        <span className="absolute top-1 left-1 grid size-5 place-items-center rounded-full bg-danger text-micro font-semibold text-danger-foreground">{i + 1}</span>
                      </div>
                      <figcaption className="text-xs">
                        <b className="font-mono">{formatTimecode(d.at_ms)}</b>{' '}
                        <span className="text-danger">−{formatPercent(d.loss, 1)}</span> <span className="text-muted">({formatPercent(d.from)} → {formatPercent(d.to)})</span>
                      </figcaption>
                    </figure>
                  );
                })}
              </div>
            )}
            {frames.source !== 'local' && drops.length > 0 && post.media && (
              <div className="flex flex-wrap items-center gap-2 text-xs text-muted">
                {frames.source === 'hub' ? (
                  <span>Bilder aus der Kopie im Hub.</span>
                ) : (
                  <>
                    <span>Die Originaldatei ist auf diesem Computer nicht bekannt.</span>
                    <Button size="sm" onClick={() => void frames.loadFromHub()} disabled={frames.loadingHub}>
                      {frames.loadingHub ? <Spinner /> : <ImageDown />}
                      Bilder aus der Hub-Kopie holen ({formatBytes(post.media.size)})
                    </Button>
                  </>
                )}
                {frames.error && <span className="text-danger">{frames.error}</span>}
              </div>
            )}
          </>
        )}
      </CardBody>
    </Card>
  );
}

/** One card per published YouTube target. */
export function RetentionFrames({ post }: { post: Post }) {
  const targets = post.targets.filter((t) => t.channel.platform === 'youtube' && t.status === 'published' && (post.kind ?? 'video') === 'video');
  if (targets.length === 0) return null;
  return (
    <>
      {targets.map((t) => (
        <RetentionCard key={t.id} post={post} target={t} />
      ))}
    </>
  );
}
