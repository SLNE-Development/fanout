/**
 * The "Bearbeiten" mode of the composer: preview, side panels from the registry and the timeline. Owns the
 * runtime state (playhead, selection, analysis, resolved sources, preview render); the project itself lives
 * in the composer's EditorProject so saving and the navigation guard stay in one place.
 */
import { Button } from '@fanout/ui/components/button';
import { cn } from '@fanout/ui/cn';
import { Notice } from '@fanout/ui/components/notice';
import { Select } from '@fanout/ui/components/select';
import { EmptyState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { TabPanel, Tabs } from '@fanout/ui/components/tabs';
import { useToast } from '@fanout/ui/components/toast';
import { useQuery } from '@tanstack/react-query';
import { convertFileSrc } from '@tauri-apps/api/core';
import { Clapperboard, Film, Magnet, Maximize2, Pause, Play, Redo2, Scissors, Trash2, Undo2, X, ZoomIn, ZoomOut } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { isCanceled, media as engineMedia, render, type Analysis, type Job, type RenderResult } from '../../../lib/engine';
import { formatTimecode } from '../../../lib/format';
import type { Media, Post } from '../../../lib/hub';
import { timelineMs, type MarkerStatus, type MediaSource, type Project } from '../../../lib/project';
import { useRouter } from '../../../lib/router';
import { createClock, EditorContext, useEditor, usePlayhead, type EditorApi, type PreviewRenderState, type Selection } from './EditorContext';
import './extensions';
import { addMarkers, removeMarkers, setMarkerStatus, type AddMarkersOptions, type MarkerInput } from './markers';
import { clipSpans, deleteClip, projectSources, sourceKey, splitAt } from './ops';
import { useEditorPanels } from './panels';
import { usePlayback } from './playback';
import { usePanelWidth } from './layout';
import { PreviewPlayer } from './PreviewPlayer';
import { playableSrc, resolveProject, resolveSource } from './resolve';
import { SAFE_ZONE_LABEL, type SafeZonePlatform } from './safeZones';
import { subtitlesAssFor } from './subtitles';
import { Timeline } from './Timeline';
import type { EditorProject } from './useEditorProject';

export function EditorWorkspace({
  editor,
  post,
  media,
  readOnly,
  channelIds,
}: {
  editor: EditorProject;
  post: Post;
  media: Media | null;
  readOnly: boolean;
  channelIds: string[];
}) {
  const { fail } = useToast();
  const [creating, setCreating] = useState(false);
  const project = editor.store.project;

  useEffect(() => {
    if (project || !media || readOnly) return;
    setCreating(true);
    editor
      .ensure(media, channelIds)
      .catch((err) => fail('Projekt konnte nicht angelegt werden', err))
      .finally(() => setCreating(false));
    // Create once when the editor opens with a video (deliberately not on every editor/channel change).
  }, [media?.id, !!project, readOnly]);

  if (!project) {
    if (creating) return <LoadingState label="Projekt wird vorbereitet…" />;
    return (
      <EmptyState
        icon={<Clapperboard />}
        title={media ? 'Noch nicht bearbeitet' : 'Noch kein Video'}
        description={media ? 'Du kannst diesen Post ansehen, aber nicht bearbeiten.' : 'Erst unter „Beitrag“ ein Video hinzufügen – dann lässt es sich hier schneiden.'}
      />
    );
  }
  return <Workspace editor={editor} project={project} post={post} media={media} readOnly={readOnly} />;
}

function useSourceData(project: Project, trust: EditorApi['trust'], media: Media | null) {
  const sources = useMemo(() => projectSources(project), [project]);
  const keys = sources.map(sourceKey).join('|');
  const [urls, setUrls] = useState<Record<string, string | undefined>>({});
  const [analyses, setAnalyses] = useState<Record<string, Analysis | null>>({});
  const [durations, setDurations] = useState<Record<string, number>>(() => (media?.duration_ms ? { [`media:${media.id}`]: media.duration_ms } : {}));
  const [analyzing, setAnalyzing] = useState(0);
  const started = useRef(new Set<string>());
  const jobs = useRef(new Set<Job<Analysis>>());

  useEffect(() => {
    let current = true;
    for (const s of sources) {
      const key = sourceKey(s);
      if (started.current.has(key)) continue;
      started.current.add(key);
      void playableSrc(s, trust)
        .then((url) => current && setUrls((u) => ({ ...u, [key]: url })))
        .catch(() => undefined);
      // Analysis (waveform, beats, silences) for video and audio sources; images need none.
      const isAnalysable = (project.video ?? []).some((c) => sourceKey(c.source) === key) || (project.audio ?? []).some((a) => sourceKey(a.source) === key);
      void resolveSource(s, trust)
        .then(async (path) => {
          const info = await engineMedia.probe(path, trust);
          if (current && !info.is_image) setDurations((d) => ({ ...d, [key]: info.duration_ms }));
          if (!isAnalysable || info.is_image) return;
          setAnalyzing((n) => n + 1);
          const job = engineMedia.analyze(path, trust);
          jobs.current.add(job);
          try {
            const a = await job.promise;
            if (current) setAnalyses((m) => ({ ...m, [key]: a }));
          } finally {
            jobs.current.delete(job);
            setAnalyzing((n) => n - 1);
          }
        })
        .catch(() => started.current.has(key) && setAnalyses((m) => ({ ...m, [key]: null })));
    }
    return () => {
      current = false;
    };
    // `keys` stands for `sources`/`project` (they change identity on every edit).
  }, [keys, trust]);

  useEffect(
    () => () => {
      jobs.current.forEach((j) => j.cancel());
      started.current.clear();
    },
    [],
  );

  return { urls, analyses, durations, analyzing: analyzing > 0 };
}

function isTyping(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el) return false;
  const tag = el.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || el.isContentEditable || el.getAttribute('role') === 'slider' || el.getAttribute('role') === 'combobox';
}

function Workspace({ editor, project, post, media, readOnly }: { editor: EditorProject; project: Project; post: Post; media: Media | null; readOnly: boolean }) {
  const { navigate } = useRouter();
  const { fail } = useToast();
  const { store, trust } = editor;
  const clock = useMemo(() => createClock(0), []);
  const [selection, setSelection] = useState<Selection>(null);
  const [safeZone, setSafeZone] = useState<SafeZonePlatform | null>(null);
  const [snapping, setSnapping] = useState(true);
  const [zoom, setZoom] = useState(60); // px per second
  const panels = useEditorPanels();
  const [panel, setPanel] = useState(panels[0]?.id ?? 'clip');
  const { urls, analyses, durations, analyzing } = useSourceData(project, trust, media);
  const playback = usePlayback(project, urls, clock);
  const duration = timelineMs(project);
  const ffmpeg = useQuery({ queryKey: ['engine', 'ffmpeg'], queryFn: engineMedia.ffmpegStatus, staleTime: 60_000 });

  // Fit the whole video into the timeline once.
  const timelineRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const panelLayout = usePanelWidth(bodyRef);
  const fit = useCallback(() => {
    const w = (timelineRef.current?.clientWidth ?? 900) - 92 - 60;
    if (duration > 0) setZoom(Math.min(400, Math.max(4, (w / duration) * 1000)));
  }, [duration]);
  const fitted = useRef(false);
  useEffect(() => {
    if (!fitted.current && duration > 0) {
      fitted.current = true;
      fit();
    }
  }, [duration, fit]);

  // ---- preview render
  const [previewRender, setPreviewRender] = useState<PreviewRenderState>({ src: null, running: false, progress: 0, error: null });
  const previewJob = useRef<Job<RenderResult> | null>(null);
  const startPreview = useCallback(async () => {
    playback.pause();
    setPreviewRender({ src: null, running: true, progress: 0, error: null });
    try {
      const resolved = await resolveProject(project, trust);
      const ass = await subtitlesAssFor(resolved, undefined, trust);
      previewJob.current = render.preview(resolved, trust, ass, (p) => setPreviewRender((s) => ({ ...s, progress: p.fraction })));
      const out = await previewJob.current.promise;
      setPreviewRender({ src: `${convertFileSrc(out.output)}?v=${out.hash}`, running: false, progress: 1, error: null });
    } catch (err) {
      setPreviewRender({ src: null, running: false, progress: 0, error: null });
      if (!isCanceled(err)) fail('Vorschau konnte nicht erstellt werden', err);
    } finally {
      previewJob.current = null;
    }
  }, [project, trust, playback, fail]);
  // A rendered preview no longer matches after an edit.
  const projectJson = JSON.stringify(project);
  const renderedFor = useRef<string | null>(null);
  useEffect(() => {
    if (previewRender.src && renderedFor.current === null) renderedFor.current = projectJson;
    if (!previewRender.src) renderedFor.current = null;
    else if (renderedFor.current !== projectJson) setPreviewRender((s) => ({ ...s, src: null }));
  }, [projectJson, previewRender.src]);

  // ---- editor api
  const update = store.update;
  const seek = playback.seek;
  const resolve = useCallback((s: MediaSource) => resolveSource(s, trust), [trust]);
  const api: EditorApi = {
    post,
    media,
    project,
    store,
    update: readOnly ? () => undefined : update,
    trust,
    readOnly,
    duration,
    clock,
    playing: playback.playing,
    play: playback.play,
    pause: playback.pause,
    toggle: playback.toggle,
    seek,
    selection,
    select: setSelection,
    markers: {
      add: (m: MarkerInput[], opts?: AddMarkersOptions) => !readOnly && update((p) => addMarkers(p, m, opts)),
      setStatus: (id: string, status: MarkerStatus) => !readOnly && update((p) => setMarkerStatus(p, id, status)),
      remove: (id: string) => !readOnly && update((p) => removeMarkers(p, (m) => m.id === id)),
    },
    resolve,
    analysisFor: (s: MediaSource) => analyses[sourceKey(s)] ?? null,
    sourceDuration: (s: MediaSource) => durations[sourceKey(s)] ?? null,
    safeZone,
    setSafeZone,
    snapping,
    previewRender: {
      ...previewRender,
      start: () => void startPreview(),
      cancel: () => previewJob.current?.cancel(),
      clear: () => setPreviewRender({ src: null, running: false, progress: 0, error: null }),
    },
  };

  // ---- keyboard
  const apiRef = useRef(api);
  apiRef.current = api;
  useEffect(() => {
    const frame = () => 1000 / (apiRef.current.project.canvas.fps || 30);
    const onKey = (e: KeyboardEvent) => {
      if (isTyping(e.target) || e.altKey) return;
      if (document.querySelector('[role="dialog"]')) return;
      const a = apiRef.current;
      const ctrl = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      if (ctrl && key === 'z' && !e.shiftKey) {
        e.preventDefault();
        if (!a.readOnly) a.store.undo();
      } else if (ctrl && (key === 'y' || (key === 'z' && e.shiftKey))) {
        e.preventDefault();
        if (!a.readOnly) a.store.redo();
      } else if (ctrl) {
        return;
      } else if (key === ' ') {
        e.preventDefault();
        playback.toggle();
      } else if (key === 'k') {
        playback.shuttle(0);
      } else if (key === 'l') {
        playback.shuttle(1);
      } else if (key === 'j') {
        playback.shuttle(-1);
      } else if (key === 'arrowleft' || key === 'arrowright') {
        e.preventDefault();
        playback.pause();
        const step = e.shiftKey ? 1000 : frame();
        a.seek(a.clock.get() + (key === 'arrowleft' ? -step : step));
      } else if (key === 'home') {
        a.seek(0);
      } else if (key === 'end') {
        a.seek(a.duration);
      } else if (key === 's' && !a.readOnly) {
        const next = splitAt(a.project, a.clock.get());
        if (next) a.update(() => next);
      } else if ((key === 'delete' || key === 'backspace') && !a.readOnly && a.selection) {
        e.preventDefault();
        const sel = a.selection;
        if (sel.kind === 'clip' && (a.project.video?.length ?? 0) > 1) a.update((p) => deleteClip(p, sel.index));
        else if (sel.kind === 'marker') a.markers.remove(sel.id);
        else if (sel.kind === 'audio') a.update((p) => ({ ...p, audio: (p.audio ?? []).filter((x) => x.id !== sel.id) }));
        else if (sel.kind === 'overlay') a.update((p) => ({ ...p, overlays: (p.overlays ?? []).filter((x) => x.id !== sel.id) }));
        a.select(null);
      } else if (key === 'escape') {
        a.select(null);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [playback]);

  // Selection must not point at a clip that no longer exists.
  const clipCount = project.video?.length ?? 0;
  useEffect(() => {
    if (selection?.kind === 'clip' && selection.index >= clipCount) setSelection(null);
  }, [clipCount, selection]);

  const active = panels.find((p) => p.id === panel) ?? panels[0];
  const vertical = project.canvas.height > project.canvas.width;
  const selectedClip = selection?.kind === 'clip' ? clipSpans(project)[selection.index] : undefined;

  return (
    <EditorContext.Provider value={api}>
      <div className="flex min-h-[560px] flex-col overflow-hidden rounded-md border border-line bg-surface" style={{ height: 'calc(100vh - 190px)' }}>
        {ffmpeg.data && !ffmpeg.data.found && (
          <Notice tone="warning" className="m-2">
            Für Vorschaubilder, Tonspur und „Vorschau rendern“ fehlt noch das Video-Werkzeug.{' '}
            <Button size="sm" variant="link" onClick={() => void navigate({ name: 'settings', section: 'media' })}>
              In den Einstellungen herunterladen
            </Button>
          </Notice>
        )}
        <Toolbar
          playback={playback}
          duration={duration}
          zoom={zoom}
          setZoom={setZoom}
          fit={fit}
          analyzing={analyzing}
          vertical={vertical}
          snapping={snapping}
          setSnapping={setSnapping}
          canDelete={!!selectedClip && clipCount > 1}
        />
        {/* Preview and timeline on the left, the tools over the full height on the right (drag the divider). */}
        <div ref={bodyRef} className="flex min-h-0 flex-1">
          <div className="flex min-w-0 flex-1 flex-col">
            <div className="flex min-h-[180px] flex-1 items-center justify-center bg-surface-sunken p-3">
              <PreviewPlayer playback={playback} urls={urls} />
            </div>
            <div ref={timelineRef}>
              <Timeline zoom={zoom} setZoom={setZoom} />
            </div>
          </div>
          <div
            {...panelLayout.separator}
            className="w-1.5 shrink-0 cursor-col-resize border-l border-line bg-surface outline-none hover:bg-primary/30 focus-visible:bg-primary/40"
          />
          <aside className="flex shrink-0 flex-col" style={{ width: panelLayout.width }} aria-label="Werkzeuge">
            <Tabs
              value={active?.id ?? ''}
              onChange={setPanel}
              label="Werkzeuge"
              listClassName="border-b border-line px-2 py-1.5"
              wrap
              tabs={panels.map((p) => ({ value: p.id, label: (
                <>
                  {p.icon}
                  {p.label}
                </>
              ) }))}
              className="min-h-0 flex-1"
            >
              {panels.map((p) => (
                <TabPanel key={p.id} value={p.id} className="min-h-0 flex-1 overflow-y-auto">
                  <p.component />
                </TabPanel>
              ))}
            </Tabs>
          </aside>
        </div>
      </div>
    </EditorContext.Provider>
  );
}

function Toolbar({
  playback,
  duration,
  zoom,
  setZoom,
  fit,
  analyzing,
  vertical,
  snapping,
  setSnapping,
  canDelete,
}: {
  playback: ReturnType<typeof usePlayback>;
  duration: number;
  zoom: number;
  setZoom: (z: number) => void;
  fit: () => void;
  analyzing: boolean;
  vertical: boolean;
  snapping: boolean;
  setSnapping: (v: boolean) => void;
  canDelete: boolean;
}) {
  const ed = useEditor();
  const t = usePlayhead(ed.clock);
  const pr = ed.previewRender;
  return (
    <div className="flex flex-wrap items-center gap-1.5 border-b border-line px-2 py-1.5">
      <Button size="icon-sm" variant="ghost" aria-label="Rückgängig" title="Rückgängig (Strg+Z)" disabled={ed.readOnly || !ed.store.canUndo} onClick={ed.store.undo}>
        <Undo2 />
      </Button>
      <Button size="icon-sm" variant="ghost" aria-label="Wiederholen" title="Wiederholen (Strg+Y)" disabled={ed.readOnly || !ed.store.canRedo} onClick={ed.store.redo}>
        <Redo2 />
      </Button>
      <span className="mx-1 h-4 w-px bg-line" aria-hidden="true" />
      <Button size="icon-sm" variant="ghost" aria-label={playback.playing ? 'Pause' : 'Abspielen'} title="Abspielen/Pause (Leertaste)" onClick={playback.toggle} disabled={!!pr.src}>
        {playback.playing ? <Pause /> : <Play />}
      </Button>
      <span className="font-mono text-xs tabular-nums" aria-live="off">
        {formatTimecode(t)} <span className="text-muted">/ {formatTimecode(duration)}</span>
        {playback.rate !== 0 && Math.abs(playback.rate) !== 1 && <span className="ml-1 text-muted">{playback.rate}×</span>}
      </span>
      <span className="mx-1 h-4 w-px bg-line" aria-hidden="true" />
      <Button
        size="icon-sm"
        variant="ghost"
        aria-label="Am Abspielpunkt teilen"
        title="Teilen (S)"
        disabled={ed.readOnly}
        onClick={() => {
          const next = splitAt(ed.project, ed.clock.get());
          if (next) ed.update(() => next);
        }}
      >
        <Scissors />
      </Button>
      <Button
        size="icon-sm"
        variant="ghost"
        aria-label="Ausgewählten Clip löschen"
        title="Löschen (Entf)"
        disabled={ed.readOnly || !canDelete}
        onClick={() => {
          const sel = ed.selection;
          if (sel?.kind === 'clip') ed.update((p) => deleteClip(p, sel.index));
          ed.select(null);
        }}
      >
        <Trash2 />
      </Button>
      <Button
        size="icon-sm"
        variant="ghost"
        aria-label="Einrasten"
        aria-pressed={snapping}
        title="Einrasten an Abspielpunkt, Clipgrenzen, Markern und Beats"
        className={cn(snapping && 'bg-surface-raised text-primary')}
        onClick={() => setSnapping(!snapping)}
      >
        <Magnet />
      </Button>
      <span className="mx-1 h-4 w-px bg-line" aria-hidden="true" />
      <Select
        className="w-40"
        value={ed.safeZone ?? 'off'}
        onChange={(v) => ed.setSafeZone(v === 'off' ? null : (v as SafeZonePlatform))}
        options={[
          { value: 'off', label: 'Sichtbereich: aus' },
          ...(['tiktok', 'reels', 'shorts'] as const).map((p) => ({ value: p, label: `Sichtbereich: ${SAFE_ZONE_LABEL[p]}`, disabled: !vertical })),
        ]}
        aria-label="Sichtbereich der Plattform einblenden"
      />
      <span className="mx-1 h-4 w-px bg-line" aria-hidden="true" />
      <Button size="icon-sm" variant="ghost" aria-label="Verkleinern" onClick={() => setZoom(Math.max(4, zoom / 1.5))}>
        <ZoomOut />
      </Button>
      <Button size="icon-sm" variant="ghost" aria-label="Vergrößern" onClick={() => setZoom(Math.min(2000, zoom * 1.5))}>
        <ZoomIn />
      </Button>
      <Button size="icon-sm" variant="ghost" aria-label="Ganzes Video zeigen" title="Ganzes Video zeigen" onClick={fit}>
        <Maximize2 />
      </Button>
      {analyzing && (
        <span className="flex items-center gap-1.5 text-micro text-muted">
          <Spinner /> Video wird analysiert…
        </span>
      )}
      <div className="ml-auto flex items-center gap-2">
        {pr.running ? (
          <>
            <span className="font-mono text-xs text-muted">{Math.round(pr.progress * 100)} %</span>
            <Button size="sm" onClick={pr.cancel}>
              <X />
              Abbrechen
            </Button>
          </>
        ) : (
          <Button size="sm" onClick={pr.start} title="Erstellt schnell eine kleine Datei, die genau zeigt, wie das fertige Video aussieht">
            <Film />
            Vorschau rendern
          </Button>
        )}
      </div>
    </div>
  );
}

