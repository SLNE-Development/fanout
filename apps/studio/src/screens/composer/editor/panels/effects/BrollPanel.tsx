/**
 * Side panel "B-Roll": suggests cutaways from the team's asset library for each part of what is said.
 *
 * Text comes from the project's subtitles, or – if there are none – from a local transcription of the clips.
 * Keywords come from the local AI (`broll_keywords`), or from a simple keyword extraction when it is not running.
 * Accepting a suggestion inserts a B-roll overlay (full frame or picture-in-picture) for the segment.
 */
import { Button } from '@fanout/ui/components/button';
import { Chip } from '@fanout/ui/components/chip';
import { Progress, Segmented } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { ErrorState, LoadingState } from '@fanout/ui/components/state';
import { Switch } from '@fanout/ui/components/switch';
import { useToast } from '@fanout/ui/components/toast';
import { useQuery } from '@tanstack/react-query';
import { convertFileSrc } from '@tauri-apps/api/core';
import { Check, Film, Image as ImageIcon, Mic, Sparkles, Trash2, X } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { isCanceled, localAi, LOCAL_AI_MISSING, media as engineMedia, transcribe, type Job, type Transcript } from '../../../../../lib/engine';
import { formatTimecode } from '../../../../../lib/format';
import { hub, type Asset } from '../../../../../lib/hub';
import type { Cue, Overlay, Project, Rect } from '../../../../../lib/project';
import { useInView } from '../../../../../lib/useInView';
import { useEditor } from '../../EditorContext';
import { clampToTimeline, clipSpans, newId, sourceKey, timelineTimeOf } from '../../ops';
import { playableSrc, rememberAssets, rememberName, resolveSource } from '../../resolve';
import { Hint, PanelSection } from '../common';
import { extractKeywords, folderPaths, matchAssets, segmentsFromCues, type Segment } from './broll';

type Placement = 'full' | 'pip';

/** Transcripts per source (kept for the session) and keyword results per post. */
const transcripts = new Map<string, Transcript>();
const keywordCache = new Map<string, { key: string; keywords: Map<number, string[]>; aiError: string | null }>();

/** Cues on the timeline from the clips' transcripts. */
function cuesFromTranscripts(p: Project): Cue[] {
  const cues: Cue[] = [];
  for (const s of clipSpans(p)) {
    const tr = transcripts.get(sourceKey(s.clip.source));
    for (const seg of tr?.segments ?? []) {
      if (seg.end_ms <= s.clip.in_ms || seg.start_ms >= s.clip.out_ms) continue;
      const a = timelineTimeOf(s, Math.max(seg.start_ms, s.clip.in_ms));
      const b = timelineTimeOf(s, Math.min(seg.end_ms, s.clip.out_ms));
      if (a !== null && b !== null && b > a) cues.push({ start_ms: Math.round(a), end_ms: Math.round(b), text: seg.text });
    }
  }
  return cues.sort((a, b) => a.start_ms - b.start_ms);
}

/** Picture-in-picture window: 16:9 on screen, top right below the platforms' top bar. */
export function pipRect(canvasW: number, canvasH: number): Rect {
  const w = 0.42;
  const h = Math.min(0.5, (w * canvasW * 9) / 16 / canvasH);
  return { x: Math.round((1 - w - 0.04) * 1000) / 1000, y: 0.09, w, h: Math.round(h * 1000) / 1000 };
}

export function BrollPanel() {
  const ed = useEditor();
  const { project, post, readOnly, trust, update, select, seek, duration } = ed;
  const { toast, fail } = useToast();
  const [placement, setPlacement] = useState<Placement>('full');
  const [kenBurns, setKenBurns] = useState(true);
  const [transcribing, setTranscribing] = useState<number | null>(null);
  const [searching, setSearching] = useState(false);
  const [, setVersion] = useState(0);
  const job = useRef<Job<Transcript> | null>(null);

  const assets = useQuery({ queryKey: ['assets', 'broll'], queryFn: () => hub.assets({}) });
  const folders = useQuery({ queryKey: ['assets', 'folders'], queryFn: hub.assetFolders });
  const folderNames = useMemo(() => folderPaths(folders.data ?? []), [folders.data]);
  const library = useMemo(() => (assets.data ?? []).filter((a) => a.kind === 'image' || a.kind === 'video'), [assets.data]);

  const fromSubtitles = !!project.subtitles?.cues?.length;
  const cues = fromSubtitles ? project.subtitles!.cues! : cuesFromTranscripts(project);
  const segments = useMemo(() => segmentsFromCues(cues), [JSON.stringify(cues)]);
  const segKey = segments.map((s) => `${s.start_ms}-${s.end_ms}:${s.text}`).join('|');
  const cached = keywordCache.get(post.id);
  const keywords = cached?.key === segKey ? cached : null;

  const transcribeClips = async () => {
    const spans = clipSpans(project);
    const sources = [...new Map(spans.map((s) => [sourceKey(s.clip.source), s.clip.source])).entries()].filter(([k]) => !transcripts.has(k));
    setTranscribing(0);
    try {
      for (const [n, [key, source]] of sources.entries()) {
        const path = await resolveSource(source, trust);
        job.current = transcribe.file(path, trust, {}, (p) => setTranscribing((n + p.fraction) / sources.length));
        transcripts.set(key, await job.current.promise);
      }
      setVersion((v) => v + 1);
    } catch (err) {
      if (!isCanceled(err)) fail('Sprache konnte nicht erkannt werden', err);
    } finally {
      job.current = null;
      setTranscribing(null);
    }
  };

  const findKeywords = async () => {
    setSearching(true);
    let aiError: string | null = null;
    const map = new Map<number, string[]>();
    try {
      const res = await localAi.brollKeywords(segments.map((s) => ({ start_ms: s.start_ms, end_ms: s.end_ms, text: s.text })));
      for (const r of res) map.set(r.index, r.keywords);
    } catch (err) {
      aiError = err instanceof Error && err.message ? err.message : LOCAL_AI_MISSING;
      for (const s of segments) map.set(s.index, extractKeywords(s.text));
    } finally {
      setSearching(false);
    }
    keywordCache.set(post.id, { key: segKey, keywords: map, aiError });
    setVersion((v) => v + 1);
  };

  const insert = (seg: Segment, asset: Asset) => {
    rememberAssets([asset]);
    rememberName({ kind: 'asset', id: asset.id }, asset.name);
    const still = asset.kind === 'image';
    const len = seg.end_ms - seg.start_ms;
    const end = Math.min(duration, seg.start_ms + (!still && asset.duration_ms ? Math.min(len, asset.duration_ms) : len));
    const overlay: Overlay = {
      id: newId('ovl'),
      kind: 'broll',
      source: { kind: 'asset', id: asset.id },
      start_ms: seg.start_ms,
      end_ms: Math.max(seg.start_ms + 200, end),
      in_ms: 0,
      rect: placement === 'pip' ? pipRect(project.canvas.width, project.canvas.height) : { x: 0, y: 0, w: 1, h: 1 },
      opacity: 1,
      fade_ms: 200,
      ...(still && kenBurns ? { ken_burns: true } : {}),
    };
    update((p) => clampToTimeline({ ...p, overlays: [...(p.overlays ?? []), overlay] }));
    select({ kind: 'overlay', id: overlay.id! });
    seek(seg.start_ms);
    toast({ tone: 'success', title: 'B-Roll eingefügt', description: 'Zu sehen in „Vorschau rendern“.' });
  };

  const insertedFor = (seg: Segment) =>
    (project.overlays ?? []).filter((o) => o.kind === 'broll' && o.source?.kind === 'asset' && o.start_ms < seg.end_ms && o.end_ms > seg.start_ms);

  return (
    <>
      <PanelSection title="B-Roll-Vorschläge">
        <Hint>Passende Bilder und Clips aus der Asset-Bibliothek für das, was gerade gesagt wird – als Zwischenschnitt oder kleines Fenster.</Hint>
        <div className="flex flex-wrap items-center gap-3">
          <Segmented
            name="broll-placement"
            label="Einfügen als"
            value={placement}
            onChange={setPlacement}
            options={[
              { value: 'full', label: 'Vollbild' },
              { value: 'pip', label: 'Bild im Bild' },
            ]}
          />
          <label className="flex items-center gap-2 text-xs" title="Bilder langsam heranzoomen und schwenken">
            <Switch checked={kenBurns} onCheckedChange={(v: boolean) => setKenBurns(v)} />
            Bilder bewegen
          </label>
        </div>
        {!cues.length ? (
          transcribing !== null ? (
            <div className="flex items-center gap-2">
              <Progress value={transcribing * 100} className="flex-1" label="Sprache wird erkannt" />
              <span className="font-mono text-xs text-muted">{Math.round(transcribing * 100)} %</span>
              <Button size="icon-sm" variant="ghost" aria-label="Abbrechen" onClick={() => job.current?.cancel()}>
                <X />
              </Button>
            </div>
          ) : (
            <>
              <Hint>Dafür braucht es den gesprochenen Text. Es gibt noch keine Untertitel – die Sprache lässt sich hier direkt erkennen (auf diesem Computer).</Hint>
              <Button size="sm" className="self-start" onClick={() => void transcribeClips()} disabled={readOnly}>
                <Mic />
                Sprache erkennen
              </Button>
            </>
          )
        ) : (
          <div className="flex flex-wrap items-center gap-2">
            <Button size="sm" onClick={() => void findKeywords()} disabled={readOnly || searching || !segments.length}>
              <Sparkles />
              {searching ? 'Stichwörter werden gesucht…' : keywords ? 'Neu vorschlagen' : 'Vorschläge suchen'}
            </Button>
            <span className="text-micro text-muted">
              {segments.length} Abschnitte {fromSubtitles ? 'aus den Untertiteln' : 'aus der Spracherkennung'}
            </span>
          </div>
        )}
        {keywords?.aiError && <Notice tone="info">{keywords.aiError} Die Stichwörter wurden deshalb einfach aus dem Text gewählt.</Notice>}
      </PanelSection>
      {keywords && (
        <PanelSection title="Vorschläge">
          {assets.isPending ? (
            <LoadingState label="Bibliothek wird geladen…" />
          ) : assets.isError ? (
            <ErrorState error={assets.error} onRetry={() => void assets.refetch()} />
          ) : library.length === 0 ? (
            <Hint>In der Asset-Bibliothek gibt es noch keine Bilder oder Clips. Mit Namen und Schlagwörtern hochgeladen, tauchen sie hier auf.</Hint>
          ) : (
            <ul className="flex flex-col gap-3">
              {segments.map((seg) => {
                const kws = keywords.keywords.get(seg.index) ?? [];
                const matches = kws.length ? matchAssets(kws, library, folderNames) : [];
                const inserted = insertedFor(seg);
                if (!kws.length && !inserted.length) return null;
                return (
                  <li key={seg.index} className="flex flex-col gap-1.5 border-b border-line/60 pb-3 last:border-b-0">
                    <button type="button" className="cursor-pointer border-0 bg-transparent p-0 text-left text-xs text-text" onClick={() => seek(seg.start_ms)}>
                      <span className="font-mono text-muted">
                        {formatTimecode(seg.start_ms)}–{formatTimecode(seg.end_ms)}
                      </span>{' '}
                      <span className="line-clamp-2">{seg.text}</span>
                    </button>
                    {kws.length > 0 && (
                      <div className="flex flex-wrap gap-1">
                        {kws.map((k) => (
                          <Chip key={k}>{k}</Chip>
                        ))}
                      </div>
                    )}
                    {inserted.map((o) => (
                      <div key={o.id} className="flex items-center gap-2 text-xs text-success">
                        <Check className="size-3.5" aria-hidden="true" />
                        <span className="min-w-0 flex-1 truncate">Eingefügt: {library.find((a) => a.id === (o.source as { id: string }).id)?.name ?? 'B-Roll'}</span>
                        <Button
                          size="icon-sm"
                          variant="ghost"
                          aria-label="Wieder entfernen"
                          title="Wieder entfernen"
                          disabled={readOnly}
                          onClick={() => update((p) => ({ ...p, overlays: (p.overlays ?? []).filter((x) => x.id !== o.id) }))}
                        >
                          <Trash2 />
                        </Button>
                      </div>
                    ))}
                    {matches.length === 0 ? (
                      kws.length > 0 && <Hint>Nichts Passendes in der Bibliothek.</Hint>
                    ) : (
                      <div className="flex flex-col gap-1">
                        {matches.map((m) => (
                          <div key={m.asset.id} className="flex items-center gap-2">
                            <AssetThumb asset={m.asset} />
                            <div className="min-w-0 flex-1">
                              <div className="truncate text-xs" title={m.asset.name}>
                                {m.asset.name}
                              </div>
                              <div className="text-micro text-muted" title={`Passt zu: ${m.matched.join(', ')}`}>
                                {Math.round(m.score * 100)} % passend
                              </div>
                            </div>
                            <Button size="sm" onClick={() => insert(seg, m.asset)} disabled={readOnly}>
                              Einfügen
                            </Button>
                          </div>
                        ))}
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </PanelSection>
      )}
    </>
  );
}

const thumbCache = new Map<string, Promise<string | null>>();

function thumbFor(asset: Asset, trust: ReturnType<typeof useEditor>['trust']): Promise<string | null> {
  let p = thumbCache.get(asset.id);
  if (!p) {
    rememberAssets([asset]);
    const source = { kind: 'asset' as const, id: asset.id };
    p =
      asset.kind === 'image'
        ? playableSrc(source, trust)
        : resolveSource(source, trust)
            .then((path) => engineMedia.frames(path, [Math.min(1000, (asset.duration_ms ?? 2000) / 2)], trust, 160))
            .then((r) => (r[0] ? convertFileSrc(r[0]) : null));
    p = p.catch(() => null);
    thumbCache.set(asset.id, p);
  }
  return p;
}

function AssetThumb({ asset }: { asset: Asset }) {
  const { trust } = useEditor();
  const [ref, inView] = useInView<HTMLDivElement>();
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    if (!inView) return;
    let current = true;
    void thumbFor(asset, trust).then((u) => current && setUrl(u));
    return () => {
      current = false;
    };
  }, [inView, asset, trust]);
  const Icon = asset.kind === 'image' ? ImageIcon : Film;
  return (
    <div ref={ref} className="grid h-9 w-16 shrink-0 place-items-center overflow-hidden rounded-[3px] bg-surface-sunken">
      {url ? <img src={url} alt="" className="size-full object-cover" draggable={false} /> : <Icon className="size-4 text-muted" aria-hidden="true" />}
    </div>
  );
}
