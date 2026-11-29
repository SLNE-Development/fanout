/**
 * Side panel "Effekte": auto-reframe (landscape → portrait with face tracking) and automatic zoom / jump-cut
 * effects. Everything runs locally; the live preview shows the result through FramingLayer.
 */
import { Button } from '@fanout/ui/components/button';
import { Progress } from '@fanout/ui/components/misc';
import { Segmented } from '@fanout/ui/components/misc';
import { Select } from '@fanout/ui/components/select';
import { Switch } from '@fanout/ui/components/switch';
import { useToast } from '@fanout/ui/components/toast';
import { Crop, Focus, Plus, RotateCcw, ScanFace, Trash2, X, ZoomIn } from 'lucide-react';
import { useRef, useState } from 'react';
import type { CropKeyframe, Project } from '../../../../../lib/project';
import { useEditor } from '../../EditorContext';
import { clipSpans, sourceKey, sourceTime, spanAt, type ClipSpan } from '../../ops';
import { playableSrc } from '../../resolve';
import { Hint, PanelSection, SliderRow, formatPercent } from '../common';
import { cropPathFromSamples, sampleTimes } from './cropPath';
import { effectsUi, useEffectsUi } from './effectsUi';
import type { TrackResult } from './faceTracker';
import { cropSize, fitKeyframesToClip, round4, upsertKey, zoomAt } from './keyframes';
import { applyJumpCutZoom, emphasisFromCues, emphasisFromMarkers, energyPeaks, spaced, zoomKeyframes, ZOOM_STYLE_LABEL, type Emphasis, type ZoomStyle } from './zoomGen';

type Target = 'vertical' | 'square' | 'portrait' | 'canvas';
const TARGETS: Record<Exclude<Target, 'canvas'>, { w: number; h: number; label: string }> = {
  vertical: { w: 1080, h: 1920, label: 'Hochformat 9:16 (TikTok, Reels, Shorts)' },
  portrait: { w: 1080, h: 1350, label: 'Hochkant 4:5 (Instagram-Feed)' },
  square: { w: 1080, h: 1080, label: 'Quadrat 1:1' },
};

/** Tracking results per clip range, kept for the session so re-running with another format is instant. */
const trackCache = new Map<string, TrackResult>();

export function EffectsPanel() {
  return (
    <>
      <ReframeSection />
      <ZoomSection />
    </>
  );
}

function useScope() {
  const { project, selection } = useEditor();
  const spans = clipSpans(project);
  const selected = selection?.kind === 'clip' ? (spans[selection.index] ?? null) : null;
  return { spans, selected };
}

// ---------------------------------------------------------------------------------------------------------
// Auto-Reframe
// ---------------------------------------------------------------------------------------------------------

function ReframeSection() {
  const ed = useEditor();
  const { project, update, readOnly, trust, analysisFor } = ed;
  const { toast, fail } = useToast();
  const ui = useEffectsUi();
  const { spans, selected } = useScope();
  const landscape = project.canvas.width > project.canvas.height;
  const [target, setTarget] = useState<Target>(landscape ? 'vertical' : 'canvas');
  const [progress, setProgress] = useState<number | null>(null);
  const abort = useRef<AbortController | null>(null);
  const framed = spans.filter((s) => s.clip.crop?.length).length;

  const run = async (scope: ClipSpan[]) => {
    if (!scope.length) return;
    const controller = new AbortController();
    abort.current = controller;
    setProgress(0);
    effectsUi.set({ editCrop: false });
    const size = target === 'canvas' ? null : TARGETS[target];
    const targetAspect = size ? size.w / size.h : project.canvas.width / project.canvas.height;
    const results: { id: string | undefined; index: number; in_ms: number; out_ms: number; crop: CropKeyframe[] }[] = [];
    let faces = 0;
    let frames = 0;
    let sameAspect = 0;
    try {
      for (const [n, s] of scope.entries()) {
        const clip = s.clip;
        const times = sampleTimes(clip.in_ms, clip.out_ms, 6);
        const key = `${sourceKey(clip.source)}|${clip.in_ms}|${clip.out_ms}`;
        let tracked = trackCache.get(key);
        if (!tracked) {
          const url = await playableSrc(clip.source, trust);
          // Loaded on first use: the face detector (WebAssembly, ~15 MB) stays out of the start-up bundle.
          const { trackSubject } = await import('./faceTracker');
          tracked = await trackSubject(url, times, { signal: controller.signal, onProgress: (f) => setProgress((n + f) / scope.length) });
          trackCache.set(key, tracked);
        }
        setProgress((n + 1) / scope.length);
        const crop = cropSize(tracked.aspect, targetAspect);
        if (crop.w > 0.995 && crop.h > 0.995) {
          sameAspect++;
          continue;
        }
        faces += tracked.faces;
        frames += tracked.samples.length;
        const cuts = (analysisFor(clip.source)?.scenes ?? []).map((c) => c.at_ms);
        results.push({ id: clip.id, index: s.index, in_ms: clip.in_ms, out_ms: clip.out_ms, crop: cropPathFromSamples(tracked.samples, { ...crop, inMs: clip.in_ms, outMs: clip.out_ms, cuts }) });
      }
      if (!results.length) {
        toast({ tone: 'info', title: 'Nichts zu tun', description: 'Das Video hat schon das gewünschte Format.' });
        return;
      }
      update((p) => applyReframe(p, results, size));
      toast({
        tone: 'success',
        title: results.length === 1 ? 'Ausschnitt angepasst' : `${results.length} Clips angepasst`,
        description:
          frames > 0 && faces / frames < 0.2
            ? 'Kaum Gesichter gefunden – der Ausschnitt folgt der Bewegung im Bild. Bei Bedarf unter „Ausschnitt bearbeiten“ nachjustieren.'
            : sameAspect
              ? `${sameAspect} Clip(s) hatten schon das richtige Format.`
              : undefined,
      });
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError')) fail('Auto-Reframe hat nicht geklappt', err);
    } finally {
      abort.current = null;
      setProgress(null);
    }
  };

  const reset = (scope: ClipSpan[]) => {
    const ids = new Set(scope.map((s) => s.index));
    update((p) => ({ ...p, video: (p.video ?? []).map((c, i) => (ids.has(i) ? withoutKey(c, 'crop') : c)) }));
    effectsUi.set({ editCrop: false });
  };

  return (
    <PanelSection title="Auto-Reframe">
      <Hint>Macht aus einem Querformat-Video ein Hochformat-Video: Gesichter und Bewegung bleiben automatisch im Bild. Läuft komplett auf diesem Computer.</Hint>
      <Select
        value={target}
        onChange={setTarget}
        aria-label="Zielformat"
        options={[
          ...Object.entries(TARGETS).map(([value, t]) => ({ value: value as Target, label: t.label })),
          { value: 'canvas' as const, label: `Aktuelles Format (${project.canvas.width}×${project.canvas.height})` },
        ]}
        disabled={readOnly || progress !== null}
      />
      {progress !== null ? (
        <div className="flex items-center gap-2">
          <Progress value={progress * 100} className="flex-1" label="Gesichter werden gesucht" />
          <span className="font-mono text-xs text-muted">{Math.round(progress * 100)} %</span>
          <Button size="icon-sm" variant="ghost" aria-label="Abbrechen" onClick={() => abort.current?.abort()}>
            <X />
          </Button>
        </div>
      ) : (
        <div className="flex flex-wrap gap-1.5">
          <Button size="sm" onClick={() => void run(spans)} disabled={readOnly || !spans.length}>
            <ScanFace />
            Ganzes Video
          </Button>
          <Button size="sm" onClick={() => selected && void run([selected])} disabled={readOnly || !selected} title={selected ? undefined : 'Erst einen Clip in der Zeitleiste anklicken'}>
            Nur Clip {selected ? selected.index + 1 : ''}
          </Button>
        </div>
      )}
      {framed > 0 && (
        <>
          <div className="flex items-center justify-between gap-2 text-xs">
            <label className="flex items-center gap-2">
              <Switch checked={ui.editCrop} onCheckedChange={(v: boolean) => effectsUi.set({ editCrop: v })} disabled={readOnly} />
              <Crop className="size-3.5 text-muted" aria-hidden="true" />
              Ausschnitt bearbeiten
            </label>
            <Button size="sm" variant="ghost" onClick={() => reset(selected ? [selected] : spans)} disabled={readOnly}>
              <RotateCcw />
              {selected ? 'Clip zurücksetzen' : 'Alles zurücksetzen'}
            </Button>
          </div>
          <Hint>
            {framed} von {spans.length} {spans.length === 1 ? 'Clip hat' : 'Clips haben'} einen Ausschnitt.{' '}
            {ui.editCrop
              ? 'Die Vorschau zeigt jetzt das ganze Bild: den Rahmen an der Stelle des Abspielpunkts ziehen (oder mit den Pfeiltasten verschieben).'
              : 'Die Vorschau zeigt das Ergebnis live.'}
          </Hint>
        </>
      )}
    </PanelSection>
  );
}

function withoutKey<C extends object>(c: C, key: keyof C): C {
  const next = { ...c };
  delete next[key];
  return next;
}

/** Sets the canvas (when a format was chosen) and the crop paths, matched to clips by id. */
export function applyReframe(
  p: Project,
  results: { id: string | undefined; index: number; in_ms: number; out_ms: number; crop: CropKeyframe[] }[],
  size: { w: number; h: number } | null,
): Project {
  const video = (p.video ?? []).map((clip, i) => {
    const r = results.find((x) => (x.id ? x.id === clip.id : x.index === i));
    if (!r || !r.crop.length) return clip;
    // The clip may have been trimmed while the tracker ran.
    return fitKeyframesToClip({ ...clip, crop: r.crop });
  });
  const canvas = size ? { ...p.canvas, width: size.w, height: size.h } : p.canvas;
  return { ...p, canvas, video };
}

// ---------------------------------------------------------------------------------------------------------
// Zoom & jump cuts
// ---------------------------------------------------------------------------------------------------------

type Sources = { energy: boolean; subtitles: boolean; markers: boolean };

/** Emphasised moments of a clip in its source time. */
function momentsFor(project: Project, span: ClipSpan, energy: { hop_ms: number; normalized: number[] } | null, use: Sources): Emphasis[] {
  const speed = span.clip.speed ?? 1;
  const toSource = (e: Emphasis): Emphasis | null => (e.t >= span.start && e.t < span.end ? { t: sourceTime(span.clip, e.t - span.start), strength: e.strength } : null);
  const events: Emphasis[] = [];
  if (use.energy && energy) events.push(...energyPeaks(energy, span.clip.in_ms, span.clip.out_ms));
  if (use.subtitles) events.push(...emphasisFromCues(project.subtitles?.cues).flatMap((e) => toSource(e) ?? []));
  if (use.markers) events.push(...emphasisFromMarkers(project.markers).flatMap((e) => toSource(e) ?? []));
  return spaced(events, 1800 * speed);
}

function ZoomSection() {
  const ed = useEditor();
  const { project, update, readOnly, analysisFor, clock } = ed;
  const { toast } = useToast();
  const { spans, selected } = useScope();
  const [style, setStyle] = useState<ZoomStyle>('punch');
  const [intensity, setIntensity] = useState(0.5);
  const hasCues = !!project.subtitles?.cues?.length;
  const hasMarkers = (project.markers ?? []).some((m) => (m.kind === 'beat' || m.kind === 'highlight') && m.status !== 'rejected');
  const [use, setUse] = useState<Sources>({ energy: true, subtitles: true, markers: true });
  const analysed = spans.some((s) => analysisFor(s.clip.source)?.energy);
  const zoomed = spans.filter((s) => s.clip.zoom?.length).length;
  const scope = selected ? [selected] : spans;
  const scopeLabel = selected ? `Clip ${selected.index + 1}` : 'ganzes Video';

  const generate = () => {
    const sources: Sources = { energy: use.energy, subtitles: use.subtitles && hasCues, markers: use.markers && hasMarkers };
    let changed = 0;
    let moments = 0;
    const keysByIndex = new Map<number, ReturnType<typeof zoomKeyframes>>();
    for (const s of scope) {
      const events = momentsFor(project, s, analysisFor(s.clip.source)?.energy ?? null, sources);
      moments += events.length;
      const keys = zoomKeyframes(s.clip.in_ms, s.clip.out_ms, events, { style, intensity, index: s.index, speed: s.clip.speed ?? 1 });
      if (keys.length) changed++;
      keysByIndex.set(s.index, keys);
    }
    update((p) => ({
      ...p,
      video: (p.video ?? []).map((c, i) => {
        const keys = keysByIndex.get(i);
        if (!keys) return c;
        return keys.length ? { ...c, zoom: keys } : withoutKey(c, 'zoom');
      }),
    }));
    toast(
      changed
        ? { tone: 'success', title: `Zoom-Effekte in ${changed} ${changed === 1 ? 'Clip' : 'Clips'}`, description: style === 'kenburns' ? undefined : `${moments} betonte Stellen gefunden.` }
        : { tone: 'info', title: 'Keine betonten Stellen gefunden', description: 'Mehr Stärke wählen, Untertitel erzeugen oder Beats als Marker setzen.' },
    );
  };

  const jumpCuts = () => {
    const { project: next, changed } = applyJumpCutZoom(project, intensity);
    if (!changed) {
      toast({ tone: 'info', title: 'Keine Jump-Cuts gefunden', description: 'Jump-Cuts sind direkt aufeinanderfolgende Clips aus derselben Aufnahme.' });
      return;
    }
    update(() => next);
    toast({ tone: 'success', title: 'Jump-Cuts betont', description: `Jeder zweite Schnitt springt näher heran (${changed} Clips).` });
  };

  const addHere = () => {
    const t = clock.get();
    const span = spanAt(project, t);
    if (!span) return;
    const src = Math.round(sourceTime(span.clip, t - span.start));
    const current = zoomAt(span.clip.zoom, src);
    update((p) => {
      const video = [...(p.video ?? [])];
      const clip = video[span.index];
      if (!clip) return p;
      const base = clip.zoom?.length ? clip.zoom : [{ at_ms: clip.in_ms, scale: 1, easing: 'smooth' as const }];
      const scale = round4(clip.zoom?.length ? current.scale : 1 + 0.25 * Math.max(0.2, intensity));
      video[span.index] = { ...clip, zoom: upsertKey(base, { at_ms: src, scale, center_x: round4(current.cx), center_y: round4(current.cy), easing: style === 'punch' ? 'hold' : 'smooth' }, 40) };
      return { ...p, video };
    });
  };

  return (
    <PanelSection title="Zoom & Jump-Cuts">
      <Hint>Zoomt automatisch an betonten Stellen heran – laute Momente, betonte Wörter, Beats. Die Vorschau zeigt den Zoom live.</Hint>
      <Segmented
        name="zoom-style"
        label="Stil"
        value={style}
        onChange={setStyle}
        options={(['gentle', 'punch', 'kenburns'] as const).map((s) => ({ value: s, label: ZOOM_STYLE_LABEL[s] }))}
      />
      <SliderRow label="Stärke" value={intensity} min={0.1} max={1} step={0.05} format={formatPercent} onChange={setIntensity} disabled={readOnly} />
      {style !== 'kenburns' && (
        <div className="flex flex-col gap-1.5 text-xs">
          <span className="text-muted">Betonte Stellen aus</span>
          <SourceToggle label="Lautstärke-Spitzen" checked={use.energy} onChange={(v) => setUse({ ...use, energy: v })} disabled={!analysed} hint={analysed ? undefined : 'Das Video wird noch analysiert.'} />
          <SourceToggle label="Untertiteln" checked={use.subtitles && hasCues} onChange={(v) => setUse({ ...use, subtitles: v })} disabled={!hasCues} hint={hasCues ? undefined : 'Noch keine Untertitel.'} />
          <SourceToggle label="Beat- und Highlight-Markern" checked={use.markers && hasMarkers} onChange={(v) => setUse({ ...use, markers: v })} disabled={!hasMarkers} hint={hasMarkers ? undefined : 'Noch keine Marker – unter „Marker“ setzen.'} />
        </div>
      )}
      <div className="flex flex-wrap gap-1.5">
        <Button size="sm" onClick={generate} disabled={readOnly || !spans.length}>
          <ZoomIn />
          Zoom-Effekte erzeugen ({scopeLabel})
        </Button>
        <Button size="sm" onClick={jumpCuts} disabled={readOnly || spans.length < 2} title="Clips aus derselben Aufnahme abwechselnd näher und weiter zeigen, damit Schnitte gewollt wirken">
          <Focus />
          Jump-Cut-Modus
        </Button>
      </div>
      <div className="flex flex-wrap gap-1.5">
        <Button size="sm" variant="ghost" onClick={addHere} disabled={readOnly || !spans.length}>
          <Plus />
          Zoom-Punkt am Abspielpunkt
        </Button>
        {zoomed > 0 && (
          <Button size="sm" variant="ghost" onClick={() => update((p) => ({ ...p, video: (p.video ?? []).map((c, i) => (scope.some((s) => s.index === i) ? withoutKey(c, 'zoom') : c)) }))} disabled={readOnly}>
            <Trash2 />
            Zoom entfernen ({scopeLabel})
          </Button>
        )}
      </div>
      {zoomed > 0 && <Hint>Zoom-Punkte in der Zeitleiste unter „Zoom“ ziehen: links/rechts verschiebt, hoch/runter ändert die Stärke, Doppelklick löscht.</Hint>}
    </PanelSection>
  );
}

function SourceToggle({ label, checked, onChange, disabled, hint }: { label: string; checked: boolean; onChange: (v: boolean) => void; disabled?: boolean; hint?: string }) {
  return (
    <label className="flex items-center gap-2" title={hint}>
      <Switch checked={checked} onCheckedChange={(v: boolean) => onChange(v)} disabled={disabled} />
      <span className={disabled ? 'text-muted' : undefined}>{label}</span>
    </label>
  );
}
