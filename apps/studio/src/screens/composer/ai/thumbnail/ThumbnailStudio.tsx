/**
 * Thumbnail editor: suggests the best frames of the video, offers templates (brand colours and fonts from the
 * asset library), text with outline/shadow, arrows and shapes, a person cut-out with outline/glow, background
 * colour/blur – and exports 1280×720 under 2 MB. Everything renders on a canvas in the webview; the caller
 * decides what happens with the result (cover, YouTube thumbnail, A/B test variant).
 */
import { Button } from '@fanout/ui/components/button';
import { cn } from '@fanout/ui/cn';
import { Dialog } from '@fanout/ui/components/dialog';
import { Textarea } from '@fanout/ui/components/input';
import { Progress, Segmented } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { Select } from '@fanout/ui/components/select';
import { Spinner } from '@fanout/ui/components/state';
import { TabPanel, Tabs } from '@fanout/ui/components/tabs';
import { useToast } from '@fanout/ui/components/toast';
import { formatBytes } from '@fanout/ui/format';
import { useQuery } from '@tanstack/react-query';
import { convertFileSrc } from '@tauri-apps/api/core';
import { ArrowRight, Circle, Download, ImagePlus, RectangleHorizontal, ScanFace, Search, Trash2, Type, Undo2 } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import { formatTimecode } from '../../../../lib/format';
import { hub, type Media } from '../../../../lib/hub';
import { cachedBlobUrl } from '../../../../lib/media';
import { media as engineMedia } from '../../../../lib/engine';
import { useUploads } from '../../../../lib/uploads';
import { SliderRow } from '../../editor/panels/common';
import { resolveSource } from '../../editor/resolve';
import { encodeThumbnail, renderThumbnail, shapeLayer, textLayer, textLines, THUMB_H, THUMB_W, type Layer, type ShapeLayer, type TextLayer, type ThumbDoc } from './compose';
import { saveImageAs, slug, storeImage } from './files';
import { findFrames, loadImage, pickBest, type FindProgress, type FrameCandidate } from './frames';
import { BASE_COLORS, brandColorsFromTags, headlineFrom, TEMPLATES, type Brand } from './templates';
import { personMask, visionSupport } from './vision';

export type ThumbnailResult = { media: Media; path: string; type: 'png' | 'jpeg'; at_ms: number };

type Tab = 'template' | 'background' | 'person' | 'layers';

const FIND_LABEL: Record<FindProgress['stage'], string> = { analyse: 'Video wird angesehen', frames: 'Bilder werden geholt', rate: 'Bilder werden bewertet' };

/** Fonts the asset library holds, registered with the webview. */
function useBrandFonts() {
  const assets = useQuery({ queryKey: ['assets', { kind: 'font' }], queryFn: () => hub.assets({ kind: 'font' }), staleTime: 5 * 60_000 });
  const [fonts, setFonts] = useState<{ family: string; label: string }[]>([]);
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      const out: { family: string; label: string }[] = [];
      for (const a of (assets.data ?? []).slice(0, 12)) {
        try {
          const url = await cachedBlobUrl(hub.assetContentPath(a.id), a.content_type);
          const family = `asset-${a.id}`;
          const face = await new FontFace(family, `url(${url})`).load();
          document.fonts.add(face);
          out.push({ family, label: a.name.replace(/\.(ttf|otf|woff2?)$/i, '') });
        } catch {
          // Unreadable font file – skip it.
        }
      }
      if (!cancelled) setFonts(out);
    })();
    return () => {
      cancelled = true;
    };
  }, [assets.data]);
  return fonts;
}

function useBrandColors(): string[] {
  const assets = useQuery({ queryKey: ['assets', { kind: 'image' }], queryFn: () => hub.assets({ kind: 'image' }), staleTime: 5 * 60_000 });
  return useMemo(() => brandColorsFromTags((assets.data ?? []).flatMap((a) => a.tags)).slice(0, 8), [assets.data]);
}

const SYSTEM_FONTS = [
  { family: 'Impact, "Arial Black", system-ui, sans-serif', label: 'Impact (fett)' },
  { family: '"Arial Black", Arial, sans-serif', label: 'Arial Black' },
  { family: '"Chakra Petch", system-ui, sans-serif', label: 'Chakra Petch' },
  { family: '"IBM Plex Sans", system-ui, sans-serif', label: 'IBM Plex Sans' },
  { family: 'Georgia, serif', label: 'Georgia' },
];

function ColorRow({ value, onChange, colors, label }: { value: string; onChange: (c: string) => void; colors: string[]; label: string }) {
  return (
    <div className="flex flex-col gap-1">
      <span className="text-xs text-muted">{label}</span>
      <div className="flex flex-wrap items-center gap-1" role="group" aria-label={label}>
        {colors.map((c) => (
          <button
            key={c}
            type="button"
            title={c}
            aria-label={`Farbe ${c}`}
            aria-pressed={value.toUpperCase() === c.toUpperCase()}
            onClick={() => onChange(c)}
            className={cn('size-5 cursor-pointer rounded-full border border-line-strong', value.toUpperCase() === c.toUpperCase() && 'ring-2 ring-primary ring-offset-1 ring-offset-surface')}
            style={{ background: c }}
          />
        ))}
        <label className="relative size-5 cursor-pointer overflow-hidden rounded-full border border-dashed border-line-strong" title="Eigene Farbe">
          <input type="color" value={value.slice(0, 7)} onChange={(e) => onChange(e.target.value.toUpperCase())} className="absolute inset-0 cursor-pointer opacity-0" aria-label={`${label}: eigene Farbe`} />
          <span className="pointer-events-none block size-full" style={{ background: value }} />
        </label>
      </div>
    </div>
  );
}

/** Bounding box of a layer in canvas px (for hit testing and the selection frame). */
function layerBox(ctx: CanvasRenderingContext2D, l: Layer, W: number, H: number): { x: number; y: number; w: number; h: number } {
  const k = H / THUMB_H;
  if (l.kind === 'text') {
    ctx.font = `${l.weight} ${l.size * k}px ${l.font}`;
    const lines = textLines(l);
    const w = Math.max(...lines.map((s) => ctx.measureText(s).width), 10);
    const h = lines.length * l.size * k * 1.05;
    const x = l.align === 'left' ? l.x * W : l.align === 'right' ? l.x * W - w : l.x * W - w / 2;
    return { x, y: l.y * H - h / 2, w, h };
  }
  return { x: (l.x - l.w / 2) * W, y: (l.y - l.h / 2) * H, w: l.w * W, h: l.h * H };
}

export function ThumbnailStudio({
  open,
  onClose,
  mediaId,
  durationMs,
  title,
  initialTimeMs,
  exportLabel,
  onExport,
}: {
  open: boolean;
  onClose: () => void;
  mediaId: string;
  durationMs: number | null;
  title: string;
  initialTimeMs?: number | null;
  /** Main action, e.g. "Als Cover verwenden". */
  exportLabel: string;
  onExport: (result: ThumbnailResult) => Promise<void> | void;
}) {
  const { toast, fail } = useToast();
  const uploads = useUploads();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [tab, setTab] = useState<Tab>('template');
  const [path, setPath] = useState<string | null>(null);
  const [frames, setFrames] = useState<FrameCandidate[] | null>(null);
  const [finding, setFinding] = useState<FindProgress | null>(null);
  const findSignal = useRef({ cancelled: false });
  const [atMs, setAtMs] = useState<number>(initialTimeMs ?? Math.round((durationMs ?? 0) * 0.3));
  const [frame, setFrame] = useState<{ img: HTMLImageElement; at: number } | null>(null);
  const [mask, setMask] = useState<{ canvas: HTMLCanvasElement | null; at: number } | null>(null);
  const [masking, setMasking] = useState(false);
  const [support, setSupport] = useState<{ cutout: boolean; faces: boolean } | null>(null);
  const [doc, setDocState] = useState<ThumbDoc>(() => TEMPLATES[0]!.build(headlineFrom(title), { colors: [], font: null }));
  const history = useRef<ThumbDoc[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [busy, setBusy] = useState<null | 'export' | 'save'>(null);
  const [format, setFormat] = useState<'png' | 'jpeg'>('png');
  const [lastSize, setLastSize] = useState<number | null>(null);
  const fonts = useBrandFonts();
  const brandColors = useBrandColors();
  const palette = [...new Set([...brandColors, ...BASE_COLORS])];
  const fontOptions = [...fonts.map((f) => ({ family: `"${f.family}", Impact, sans-serif`, label: `${f.label} (Marke)` })), ...SYSTEM_FONTS];
  const brand: Brand = { colors: brandColors, font: fonts[0]?.family ?? null };

  const setDoc = useCallback((fn: (d: ThumbDoc) => ThumbDoc, record = true) => {
    setDocState((d) => {
      if (record) history.current = [...history.current.slice(-29), d];
      return fn(d);
    });
  }, []);
  const undo = () => {
    const prev = history.current.pop();
    if (prev) setDocState(prev);
  };

  // Local file of the video.
  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    resolveSource({ kind: 'media', id: mediaId }, 'trusted')
      .then((p) => !cancelled && setPath(p))
      .catch((err) => fail('Video nicht verfügbar', err));
    void visionSupport().then((s) => !cancelled && setSupport(s));
    return () => {
      cancelled = true;
    };
  }, [open, mediaId]);

  // Full-size frame at the chosen time.
  useEffect(() => {
    if (!path) return;
    let cancelled = false;
    void engineMedia
      .frames(path, [atMs], 'trusted', 1920)
      .then(async ([file]) => {
        if (!file || cancelled) return;
        const img = await loadImage(convertFileSrc(file));
        if (!cancelled) setFrame({ img, at: atMs });
      })
      .catch((err) => !cancelled && fail('Bild konnte nicht geholt werden', err));
    return () => {
      cancelled = true;
    };
  }, [path, atMs]);

  // Person mask when the cut-out is on (computed once per frame).
  useEffect(() => {
    if (!doc.cutout.enabled || !frame || mask?.at === frame.at || !support?.cutout) return;
    let cancelled = false;
    setMasking(true);
    void personMask(frame.img)
      .then((canvas) => !cancelled && setMask({ canvas, at: frame.at }))
      .finally(() => !cancelled && setMasking(false));
    return () => {
      cancelled = true;
    };
  }, [doc.cutout.enabled, frame, support?.cutout]);

  const assets = useMemo(
    () => ({ frame: frame?.img ?? null, frameW: frame?.img.naturalWidth ?? 1, frameH: frame?.img.naturalHeight ?? 1, mask: mask && frame && mask.at === frame.at ? mask.canvas : null }),
    [frame, mask],
  );

  // Draw.
  useEffect(() => {
    const c = canvasRef.current;
    if (!c) return;
    renderThumbnail(c, doc, assets);
    const sel = doc.layers.find((l) => l.id === selected);
    const ctx = c.getContext('2d');
    if (sel && ctx) {
      const b = layerBox(ctx, sel, c.width, c.height);
      ctx.save();
      ctx.strokeStyle = '#3B82F6';
      ctx.setLineDash([10, 6]);
      ctx.lineWidth = 3;
      ctx.strokeRect(b.x - 6, b.y - 6, b.w + 12, b.h + 12);
      ctx.restore();
    }
  }, [doc, assets, selected]);

  const find = async () => {
    if (!path || !durationMs) return;
    findSignal.current = { cancelled: false };
    setFinding({ stage: 'analyse', fraction: 0 });
    try {
      const all = await findFrames(path, durationMs, { onProgress: setFinding, signal: findSignal.current });
      const best = pickBest(all, 8, Math.max(2000, durationMs / 40));
      setFrames(best);
      if (best[0]) setAtMs(best[0].at_ms);
    } catch (err) {
      fail('Bilder konnten nicht gesucht werden', err);
    } finally {
      setFinding(null);
    }
  };

  const applyTemplate = (id: string) => {
    const t = TEMPLATES.find((x) => x.id === id);
    if (!t) return;
    const headline = doc.layers.find((l): l is TextLayer => l.kind === 'text')?.text.replace(/\n/g, ' ') ?? headlineFrom(title);
    setDoc(() => t.build(headline, brand));
    setSelected(null);
  };

  const updateLayer = (id: string, patch: Partial<TextLayer> | Partial<ShapeLayer>, record = true) =>
    setDoc((d) => ({ ...d, layers: d.layers.map((l) => (l.id === id ? ({ ...l, ...patch } as Layer) : l)) }), record);
  const removeLayer = (id: string) => {
    setDoc((d) => ({ ...d, layers: d.layers.filter((l) => l.id !== id) }));
    setSelected(null);
  };
  const addLayer = (l: Layer) => {
    setDoc((d) => ({ ...d, layers: [...d.layers, l] }));
    setSelected(l.id);
    setTab('layers');
  };

  // Dragging layers (or the frame when nothing is hit).
  const drag = useRef<{ id: string | null; startX: number; startY: number; ox: number; oy: number } | null>(null);
  const onPointerDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const c = canvasRef.current;
    const ctx = c?.getContext('2d');
    if (!c || !ctx) return;
    const rect = c.getBoundingClientRect();
    const px = ((e.clientX - rect.left) / rect.width) * c.width;
    const py = ((e.clientY - rect.top) / rect.height) * c.height;
    const hit = [...doc.layers].reverse().find((l) => {
      const b = layerBox(ctx, l, c.width, c.height);
      return px >= b.x - 10 && px <= b.x + b.w + 10 && py >= b.y - 10 && py <= b.y + b.h + 10;
    });
    history.current = [...history.current.slice(-29), doc];
    c.setPointerCapture(e.pointerId);
    if (hit) {
      setSelected(hit.id);
      drag.current = { id: hit.id, startX: e.clientX, startY: e.clientY, ox: hit.x, oy: hit.y };
    } else {
      setSelected(null);
      drag.current = { id: null, startX: e.clientX, startY: e.clientY, ox: doc.frame.x, oy: doc.frame.y };
    }
  };
  const onPointerMove = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const d = drag.current;
    const c = canvasRef.current;
    if (!d || !c) return;
    const rect = c.getBoundingClientRect();
    const dx = (e.clientX - d.startX) / rect.width;
    const dy = (e.clientY - d.startY) / rect.height;
    if (d.id) updateLayer(d.id, { x: Math.max(0, Math.min(1, d.ox + dx)), y: Math.max(0, Math.min(1, d.oy + dy)) }, false);
    // Moving the frame: dragging right shows more of the left side.
    else setDoc((doc) => ({ ...doc, frame: { ...doc.frame, x: Math.max(0, Math.min(1, d.ox - dx / doc.frame.zoom)), y: Math.max(0, Math.min(1, d.oy - dy / doc.frame.zoom)) } }), false);
  };
  const onPointerUp = () => {
    drag.current = null;
  };

  const exportImage = async (): Promise<{ path: string; type: 'png' | 'jpeg'; size: number } | null> => {
    const c = document.createElement('canvas');
    c.width = THUMB_W;
    c.height = THUMB_H;
    renderThumbnail(c, doc, assets);
    const { blob, type } = await encodeThumbnail(c, format);
    setLastSize(blob.size);
    return { path: await storeImage(blob), type, size: blob.size };
  };

  const finish = async () => {
    setBusy('export');
    try {
      const img = await exportImage();
      if (!img) return;
      const media = await uploads.start<Media>({
        kind: 'media',
        path: img.path,
        query: { filename: `${slug(title)}-thumbnail.${img.type === 'png' ? 'png' : 'jpg'}`, width: String(THUMB_W), height: String(THUMB_H) },
        note: 'Thumbnail',
      });
      await onExport({ media, path: img.path, type: img.type, at_ms: atMs });
      onClose();
    } catch (err) {
      fail('Thumbnail konnte nicht übernommen werden', err);
    } finally {
      setBusy(null);
    }
  };

  const saveAs = async () => {
    setBusy('save');
    try {
      const img = await exportImage();
      if (img && (await saveImageAs(img.path, img.type, `${slug(title)}-thumbnail`))) toast({ tone: 'success', title: 'Thumbnail gespeichert', description: formatBytes(img.size) });
    } catch (err) {
      fail('Speichern fehlgeschlagen', err);
    } finally {
      setBusy(null);
    }
  };

  const sel = doc.layers.find((l) => l.id === selected) ?? null;
  const cut = doc.cutout;
  const bg = doc.background;

  return (
    <Dialog
      open={open}
      onOpenChange={(o) => {
        if (!o) {
          findSignal.current.cancelled = true;
          onClose();
        }
      }}
      title="Thumbnail gestalten"
      className="max-h-[92vh] w-[1180px]"
      footer={
        <>
          <span className="mr-auto self-center text-xs text-muted">1280 × 720 · {lastSize ? `zuletzt ${formatBytes(lastSize)}` : 'höchstens 2 MB'}</span>
          <Segmented name="thumb-format" label="Dateiformat" value={format} onChange={setFormat} options={[{ value: 'png', label: 'PNG' }, { value: 'jpeg', label: 'JPEG' }]} />
          <Button onClick={() => void saveAs()} disabled={!!busy || !frame}>
            {busy === 'save' ? <Spinner /> : <Download aria-hidden="true" />}
            Speichern unter…
          </Button>
          <Button variant="primary" onClick={() => void finish()} disabled={!!busy || !frame}>
            {busy === 'export' ? <Spinner /> : <ImagePlus aria-hidden="true" />}
            {exportLabel}
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-[minmax(0,1fr)_330px] gap-4">
        <div className="flex min-w-0 flex-col gap-3">
          <div className="relative overflow-hidden rounded-md border border-line bg-surface-sunken">
            <canvas
              ref={canvasRef}
              width={THUMB_W}
              height={THUMB_H}
              className="block aspect-video w-full cursor-move touch-none"
              aria-label="Thumbnail-Vorschau – Texte und Formen lassen sich verschieben"
              onPointerDown={onPointerDown}
              onPointerMove={onPointerMove}
              onPointerUp={onPointerUp}
              onPointerCancel={onPointerUp}
            />
            {!frame && (
              <div className="absolute inset-0 grid place-items-center text-xs text-muted">
                <Spinner label="Bild wird geladen" />
              </div>
            )}
          </div>
          <div className="flex items-center gap-2">
            <Button size="sm" onClick={undo} disabled={history.current.length === 0} title="Rückgängig">
              <Undo2 aria-hidden="true" />
              Rückgängig
            </Button>
            <span className="text-xs text-muted">Ziehen verschiebt Texte und Formen, auf freier Fläche den Bildausschnitt.</span>
          </div>

          <section className="flex flex-col gap-2" aria-label="Bild aus dem Video">
            <div className="flex items-center gap-2">
              <span className="text-ui font-semibold">Bild aus dem Video</span>
              <span className="font-mono text-xs text-muted">{formatTimecode(atMs)}</span>
              <Button size="sm" className="ml-auto" onClick={() => void find()} disabled={!path || !durationMs || !!finding}>
                {finding ? <Spinner /> : <Search aria-hidden="true" />}
                Beste Bilder finden
              </Button>
            </div>
            {durationMs ? (
              <SliderRow label="Zeitpunkt" value={atMs} min={0} max={Math.max(0, durationMs - 100)} step={100} format={(v) => formatTimecode(v)} onChange={(v) => setAtMs(Math.round(v))} />
            ) : null}
            {finding && (
              <div className="flex flex-col gap-1 text-xs text-muted">
                {FIND_LABEL[finding.stage]}…
                <Progress value={finding.fraction * 100} label="Fortschritt der Bildsuche" />
              </div>
            )}
            {support && !support.faces && frames && (
              <p className="text-micro text-muted">Bewertet nach Schärfe, Belichtung und lebhaften Stellen. Gesichtserkennung ist auf diesem Computer nicht eingerichtet.</p>
            )}
            {frames && frames.length === 0 && <p className="text-xs text-muted">Keine brauchbaren Bilder gefunden – den Zeitpunkt bitte von Hand wählen.</p>}
            {frames && frames.length > 0 && (
              <div className="grid grid-cols-4 gap-2">
                {frames.map((f, i) => (
                  <button
                    key={f.at_ms}
                    type="button"
                    onClick={() => setAtMs(f.at_ms)}
                    aria-pressed={atMs === f.at_ms}
                    className={cn('relative cursor-pointer overflow-hidden rounded-sm border border-line p-0', atMs === f.at_ms && 'ring-2 ring-primary')}
                    title={`Schärfe ${Math.round(f.sharpness)}${f.faces?.length ? ` · ${f.faces.length} Gesicht(er)` : ''}`}
                  >
                    <img src={f.src} alt={`Bild bei ${formatTimecode(f.at_ms)}`} className="block aspect-video w-full object-cover" />
                    <span className="absolute bottom-0.5 left-1 font-mono text-[10px] text-white drop-shadow">{formatTimecode(f.at_ms)}</span>
                    {i === 0 && <span className="absolute top-0.5 left-1 rounded-sm bg-primary px-1 text-[10px] font-semibold text-primary-foreground">Bester</span>}
                    {!!f.faces?.length && <ScanFace className="absolute top-0.5 right-1 size-3.5 text-white drop-shadow" aria-label="Gesicht erkannt" />}
                  </button>
                ))}
              </div>
            )}
          </section>
        </div>

        <div className="flex min-w-0 flex-col gap-3">
          <Tabs
            value={tab}
            onChange={setTab}
            label="Werkzeuge"
            tabs={[
              { value: 'template', label: 'Vorlage' },
              { value: 'background', label: 'Hintergrund' },
              { value: 'person', label: 'Person' },
              { value: 'layers', label: 'Text & Formen' },
            ]}
          >
            <TabPanel value="template" className="flex flex-col gap-2 pt-3">
              {TEMPLATES.map((t) => (
                <Button key={t.id} className="justify-start" onClick={() => applyTemplate(t.id)} disabled={t.needsCutout && support?.cutout === false} title={t.needsCutout && support?.cutout === false ? 'Braucht das Freistellen der Person' : undefined}>
                  {t.label}
                </Button>
              ))}
              <p className="text-micro text-muted">
                Vorlagen übernehmen den Text und nutzen die Farben und Schriften aus der Asset-Bibliothek (Farben: Bilder mit einem Farbcode wie #E30613 als Schlagwort).
              </p>
            </TabPanel>

            <TabPanel value="background" className="flex flex-col gap-3 pt-3">
              <Segmented
                name="thumb-bg"
                label="Hintergrund"
                value={bg.mode}
                onChange={(mode) => setDoc((d) => ({ ...d, background: { ...d.background, mode } }))}
                options={[
                  { value: 'frame', label: 'Bild' },
                  { value: 'blur', label: 'Unscharf' },
                  { value: 'color', label: 'Farbe' },
                ]}
              />
              {bg.mode === 'blur' && <SliderRow label="Unschärfe" value={bg.blur} min={2} max={60} step={1} format={(v) => `${v}`} onChange={(blur) => setDoc((d) => ({ ...d, background: { ...d.background, blur } }), false)} />}
              {bg.mode === 'color' && (
                <>
                  <ColorRow label="Farbe" value={bg.color} colors={palette} onChange={(color) => setDoc((d) => ({ ...d, background: { ...d.background, color } }))} />
                  <ColorRow label="Verlauf zu" value={bg.color2 || bg.color} colors={palette} onChange={(color2) => setDoc((d) => ({ ...d, background: { ...d.background, color2 } }))} />
                  {bg.color2 && (
                    <Button size="sm" variant="ghost" className="self-start" onClick={() => setDoc((d) => ({ ...d, background: { ...d.background, color2: '' } }))}>
                      Ohne Verlauf
                    </Button>
                  )}
                </>
              )}
              <SliderRow label="Abdunkeln" value={bg.dim} min={0} max={0.8} step={0.05} format={(v) => `${Math.round(v * 100)} %`} onChange={(dim) => setDoc((d) => ({ ...d, background: { ...d.background, dim } }), false)} />
              <SliderRow label="Bild vergrößern" value={doc.frame.zoom} min={1} max={3} step={0.05} format={(v) => `${v.toFixed(2)}×`} onChange={(zoom) => setDoc((d) => ({ ...d, frame: { ...d.frame, zoom } }), false)} />
            </TabPanel>

            <TabPanel value="person" className="flex flex-col gap-3 pt-3">
              {support?.cutout === false ? (
                <Notice tone="warning">Das Freistellen ist auf diesem Computer nicht verfügbar (Bildmodell fehlt).</Notice>
              ) : (
                <>
                  <Button
                    variant={cut.enabled ? 'default' : 'primary'}
                    onClick={() => setDoc((d) => ({ ...d, cutout: { ...d.cutout, enabled: !d.cutout.enabled }, background: !d.cutout.enabled && d.background.mode === 'frame' ? { ...d.background, mode: 'blur' } : d.background }))}
                  >
                    {masking ? <Spinner /> : <ScanFace aria-hidden="true" />}
                    {cut.enabled ? 'Freistellen aus' : 'Person freistellen'}
                  </Button>
                  {cut.enabled && mask && !mask.canvas && !masking && <p className="text-xs text-muted">Keine Person erkannt.</p>}
                  {cut.enabled && (
                    <>
                      <SliderRow label="Umriss" value={cut.outline} min={0} max={30} step={1} format={(v) => `${v}`} onChange={(outline) => setDoc((d) => ({ ...d, cutout: { ...d.cutout, outline } }), false)} />
                      <ColorRow label="Farbe des Umrisses" value={cut.outlineColor} colors={palette} onChange={(outlineColor) => setDoc((d) => ({ ...d, cutout: { ...d.cutout, outlineColor } }))} />
                      <SliderRow label="Leuchten" value={cut.glow} min={0} max={60} step={1} format={(v) => `${v}`} onChange={(glow) => setDoc((d) => ({ ...d, cutout: { ...d.cutout, glow } }), false)} />
                      <ColorRow label="Farbe des Leuchtens" value={cut.glowColor} colors={palette} onChange={(glowColor) => setDoc((d) => ({ ...d, cutout: { ...d.cutout, glowColor } }))} />
                      <SliderRow label="Größe" value={cut.scale} min={0.6} max={1.8} step={0.02} format={(v) => `${Math.round(v * 100)} %`} onChange={(scale) => setDoc((d) => ({ ...d, cutout: { ...d.cutout, scale } }), false)} />
                      <SliderRow label="Nach links / rechts" value={cut.dx} min={-0.5} max={0.5} step={0.01} format={(v) => `${Math.round(v * 100)}`} onChange={(dx) => setDoc((d) => ({ ...d, cutout: { ...d.cutout, dx } }), false)} />
                      <SliderRow label="Nach oben / unten" value={cut.dy} min={-0.5} max={0.5} step={0.01} format={(v) => `${Math.round(v * 100)}`} onChange={(dy) => setDoc((d) => ({ ...d, cutout: { ...d.cutout, dy } }), false)} />
                    </>
                  )}
                </>
              )}
            </TabPanel>

            <TabPanel value="layers" className="flex flex-col gap-3 pt-3">
              <div className="flex flex-wrap gap-1.5">
                <Button size="sm" onClick={() => addLayer(textLayer({ font: brand.font ? `"${brand.font}", Impact, sans-serif` : undefined, color: brandColors[0] ?? '#FFFFFF' }))}>
                  <Type aria-hidden="true" />
                  Text
                </Button>
                <Button size="sm" onClick={() => addLayer(shapeLayer('arrow', { color: brandColors[1] ?? '#FF2D2D' }))}>
                  <ArrowRight aria-hidden="true" />
                  Pfeil
                </Button>
                <Button size="sm" onClick={() => addLayer(shapeLayer('circle', { color: brandColors[1] ?? '#FF2D2D' }))}>
                  <Circle aria-hidden="true" />
                  Kreis
                </Button>
                <Button size="sm" onClick={() => addLayer(shapeLayer('rect', { color: brandColors[0] ?? '#FFD400' }))}>
                  <RectangleHorizontal aria-hidden="true" />
                  Rahmen
                </Button>
              </div>
              {doc.layers.length > 1 && (
                <div className="flex flex-wrap gap-1" role="group" aria-label="Ebenen">
                  {doc.layers.map((l, i) => (
                    <Button key={l.id} size="sm" variant={l.id === selected ? 'primary' : 'ghost'} onClick={() => setSelected(l.id)}>
                      {l.kind === 'text' ? `Text ${i + 1}` : l.kind === 'arrow' ? 'Pfeil' : l.kind === 'circle' ? 'Kreis' : 'Rahmen'}
                    </Button>
                  ))}
                </div>
              )}
              {!sel && <p className="text-xs text-muted">Ein Element in der Vorschau anklicken, um es zu bearbeiten.</p>}
              {sel?.kind === 'text' && <TextEditor layer={sel} palette={palette} fonts={fontOptions} onChange={(p, r) => updateLayer(sel.id, p, r)} onRemove={() => removeLayer(sel.id)} />}
              {sel && sel.kind !== 'text' && <ShapeEditor layer={sel} palette={palette} onChange={(p, r) => updateLayer(sel.id, p, r)} onRemove={() => removeLayer(sel.id)} />}
            </TabPanel>
          </Tabs>
        </div>
      </div>
    </Dialog>
  );
}

function TextEditor({
  layer,
  palette,
  fonts,
  onChange,
  onRemove,
}: {
  layer: TextLayer;
  palette: string[];
  fonts: { family: string; label: string }[];
  onChange: (patch: Partial<TextLayer>, record?: boolean) => void;
  onRemove: () => void;
}) {
  const fontValue = fonts.some((f) => f.family === layer.font) ? layer.font : fonts[0]?.family ?? layer.font;
  return (
    <div className="flex flex-col gap-2.5">
      <Textarea rows={2} value={layer.text} aria-label="Text" onChange={(e) => onChange({ text: e.target.value }, false)} onBlur={(e) => onChange({ text: e.target.value })} />
      <Select aria-label="Schrift" value={fontValue} onChange={(font) => onChange({ font })} options={fonts.map((f) => ({ value: f.family, label: f.label }))} />
      <div className="flex flex-wrap items-center gap-2">
        <Segmented
          name="text-weight"
          label="Stärke"
          value={String(layer.weight) as '400' | '700' | '900'}
          onChange={(w) => onChange({ weight: Number(w) as TextLayer['weight'] })}
          options={[
            { value: '400', label: 'Normal' },
            { value: '700', label: 'Fett' },
            { value: '900', label: 'Extra' },
          ]}
        />
        <Segmented
          name="text-align"
          label="Ausrichtung"
          value={layer.align}
          onChange={(align) => onChange({ align })}
          options={[
            { value: 'left', label: 'Links' },
            { value: 'center', label: 'Mitte' },
            { value: 'right', label: 'Rechts' },
          ]}
        />
        <Button size="sm" variant={layer.uppercase ? 'primary' : 'default'} onClick={() => onChange({ uppercase: !layer.uppercase })} aria-pressed={layer.uppercase}>
          GROSS
        </Button>
      </div>
      <SliderRow label="Größe" value={layer.size} min={30} max={240} step={2} format={(v) => `${v}`} onChange={(size) => onChange({ size }, false)} />
      <ColorRow label="Textfarbe" value={layer.color} colors={palette} onChange={(color) => onChange({ color })} />
      <SliderRow label="Kontur" value={layer.outline} min={0} max={24} step={1} format={(v) => `${v}`} onChange={(outline) => onChange({ outline }, false)} />
      {layer.outline > 0 && <ColorRow label="Konturfarbe" value={layer.outlineColor} colors={palette} onChange={(outlineColor) => onChange({ outlineColor })} />}
      <SliderRow label="Schatten" value={layer.shadow} min={0} max={40} step={1} format={(v) => `${v}`} onChange={(shadow) => onChange({ shadow }, false)} />
      <ColorRow label="Fläche hinter dem Text" value={layer.box || '#000000'} colors={palette} onChange={(box) => onChange({ box })} />
      {layer.box && (
        <Button size="sm" variant="ghost" className="self-start" onClick={() => onChange({ box: '' })}>
          Ohne Fläche
        </Button>
      )}
      <SliderRow label="Drehen" value={layer.rotate} min={-30} max={30} step={1} format={(v) => `${v}°`} onChange={(rotate) => onChange({ rotate }, false)} />
      <Button size="sm" variant="danger" className="self-start" onClick={onRemove}>
        <Trash2 aria-hidden="true" />
        Text entfernen
      </Button>
    </div>
  );
}

function ShapeEditor({ layer, palette, onChange, onRemove }: { layer: ShapeLayer; palette: string[]; onChange: (patch: Partial<ShapeLayer>, record?: boolean) => void; onRemove: () => void }) {
  return (
    <div className="flex flex-col gap-2.5">
      <ColorRow label="Farbe" value={layer.color} colors={palette} onChange={(color) => onChange({ color })} />
      <SliderRow label="Breite" value={layer.w} min={0.03} max={1} step={0.01} format={(v) => `${Math.round(v * 100)} %`} onChange={(w) => onChange({ w }, false)} />
      <SliderRow label="Höhe" value={layer.h} min={0.03} max={1} step={0.01} format={(v) => `${Math.round(v * 100)} %`} onChange={(h) => onChange({ h }, false)} />
      <SliderRow label="Linienstärke" value={layer.thickness} min={2} max={40} step={1} format={(v) => `${v}`} onChange={(thickness) => onChange({ thickness }, false)} />
      <SliderRow label="Drehen" value={layer.rotate} min={-180} max={180} step={1} format={(v) => `${v}°`} onChange={(rotate) => onChange({ rotate }, false)} />
      <Button size="sm" variant={layer.fill ? 'primary' : 'default'} className="self-start" aria-pressed={layer.fill} onClick={() => onChange({ fill: !layer.fill })}>
        Gefüllt
      </Button>
      <Button size="sm" variant="danger" className="self-start" onClick={onRemove}>
        <Trash2 aria-hidden="true" />
        Entfernen
      </Button>
    </div>
  );
}
