/**
 * The timeline: zoomable ruler, playhead, tracks for video clips (thumbnails + waveform), overlays, music,
 * subtitles and markers. Clips can be trimmed at both edges, dragged to reorder and selected; music and
 * overlays can be moved. Edges snap to the playhead, clip edges, markers and beats.
 */
import { cn } from '@fanout/ui/cn';
import { convertFileSrc } from '@tauri-apps/api/core';
import { Check, X } from 'lucide-react';
import { memo, useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from 'react';
import { media as engineMedia } from '../../../lib/engine';
import { formatDuration } from '../../../lib/format';
import { timelineMs, type Clip, type MediaSource, type Project } from '../../../lib/project';
import { useEditor, usePlayhead } from './EditorContext';
import { MARKER_COLOR, MARKER_LABEL, setMarkerStatus } from './markers';
import { clipSpans, clampToTimeline, dropIndex, moveClip, snap, snapCandidates, sourceKey, timelineTimeOf, trimClip, type ClipSpan } from './ops';
import { useTimelineLanes } from './timelineLanes';

const LABEL_W = 92;
const PAD_END = 160;
const ROW = { ruler: 24, video: 52, wave: 30, overlays: 22, audio: 30, subtitles: 20, markers: 22 } as const;
const STEPS = [100, 250, 500, 1000, 2000, 5000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000];
const SNAP_PX = 8;

function tickLabel(ms: number, step: number): string {
  if (step >= 1000) return formatDuration(ms);
  const s = Math.floor(ms / 1000);
  return `${formatDuration(s * 1000)},${Math.round((ms % 1000) / 100)}`;
}

type Drag =
  | { kind: 'trim'; index: number; edge: 'start' | 'end'; x0: number; base: Project; clip: Clip; span: ClipSpan }
  | { kind: 'move-clip'; index: number; x0: number; moved: boolean; over: number | null }
  | { kind: 'move-audio'; id: string; x0: number; base: Project; start0: number }
  | { kind: 'trim-audio'; id: string; x0: number; base: Project; out0: number }
  | { kind: 'move-overlay'; id: string; x0: number; base: Project; start0: number; end0: number }
  | { kind: 'scrub' };

export function Timeline({ zoom, setZoom }: { zoom: number; setZoom: (z: number) => void }) {
  const ed = useEditor();
  const { project, update, clock, selection, select, readOnly, snapping } = ed;
  const scrollRef = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [snapLine, setSnapLine] = useState<number | null>(null);
  const lanes = useTimelineLanes();
  const total = timelineMs(project);
  const px = zoom / 1000; // px per ms
  const spans = useMemo(() => clipSpans(project), [project]);
  const width = Math.max(total * px + PAD_END, 300);

  // Beats of every clip's source, mapped onto the timeline.
  const beats = useMemo(() => {
    const out: number[] = [];
    for (const s of spans) {
      const b = ed.analysisFor(s.clip.source)?.beats?.beats_ms ?? [];
      for (const ms of b) {
        const t = timelineTimeOf(s, ms);
        if (t !== null) out.push(t);
      }
    }
    return out;
  }, [spans, ed]);

  const timeAt = (clientX: number) => {
    const el = scrollRef.current;
    if (!el) return 0;
    const rect = el.getBoundingClientRect();
    return Math.max(0, (clientX - rect.left + el.scrollLeft) / px);
  };

  const snapT = (t: number, exclude: number[] = []) => {
    if (!snapping) return t;
    const candidates = snapCandidates(project, clock.get(), beats).filter((c) => !exclude.some((e) => Math.abs(e - c) < 1));
    const r = snap(t, candidates, SNAP_PX / px);
    setSnapLine(r.snapped ? r.t : null);
    return r.t;
  };

  // Keep the playhead in view while it moves.
  useEffect(
    () =>
      clock.subscribe(() => {
        const el = scrollRef.current;
        if (!el || drag) return;
        const x = clock.get() * px;
        if (x < el.scrollLeft || x > el.scrollLeft + el.clientWidth - 40) el.scrollLeft = Math.max(0, x - el.clientWidth * 0.2);
      }),
    [clock, px, drag],
  );

  // Ctrl + mouse wheel zooms around the pointer.
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      const rect = el.getBoundingClientRect();
      const t = (e.clientX - rect.left + el.scrollLeft) / px;
      const next = Math.min(2000, Math.max(4, zoom * (e.deltaY < 0 ? 1.2 : 1 / 1.2)));
      setZoom(next);
      requestAnimationFrame(() => (el.scrollLeft = Math.max(0, t * (next / 1000) - (e.clientX - rect.left))));
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [px, zoom, setZoom]);

  const begin = (e: ReactPointerEvent, d: Drag) => {
    if (readOnly && d.kind !== 'scrub') return;
    e.stopPropagation();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    setDrag(d);
  };

  const onMove = (e: ReactPointerEvent) => {
    if (!drag) return;
    const dt = (e.clientX - ('x0' in drag ? drag.x0 : 0)) / px;
    switch (drag.kind) {
      case 'scrub':
        ed.seek(snapping ? snapT(timeAt(e.clientX)) : timeAt(e.clientX));
        break;
      case 'trim': {
        const { clip, span, edge, base, index } = drag;
        const speed = clip.speed ?? 1;
        const dur = ed.sourceDuration(clip.source);
        if (edge === 'end') {
          const edgeT = snapT(span.end + dt, [span.end]);
          update(() => trimClip(base, index, 'end', clip.out_ms + (edgeT - span.end) * speed, dur), { coalesce: `trim-${clip.id}` });
        } else {
          let src = clip.in_ms + dt * speed;
          // Snap the new start to the frame under the playhead.
          const ph = clock.get();
          if (snapping && ph > span.start && ph < span.end) {
            const phSrc = clip.in_ms + (ph - span.start) * speed;
            if (Math.abs(phSrc - src) / speed <= SNAP_PX / px) {
              src = phSrc;
              setSnapLine(span.start);
            } else setSnapLine(null);
          }
          update(() => trimClip(base, index, 'start', src, dur), { coalesce: `trim-${clip.id}` });
        }
        break;
      }
      case 'move-clip': {
        const moved = drag.moved || Math.abs(e.clientX - drag.x0) > 4;
        setDrag({ ...drag, moved, over: moved ? dropIndex(project, timeAt(e.clientX), drag.index) : null });
        break;
      }
      case 'move-audio': {
        const track = drag.base.audio?.find((a) => a.id === drag.id);
        if (!track) break;
        const start = Math.max(0, snapT(drag.start0 + dt, [drag.start0]));
        update(() => clampToTimeline({ ...drag.base, audio: (drag.base.audio ?? []).map((a) => (a.id === drag.id ? { ...a, start_ms: Math.round(start) } : a)) }), {
          coalesce: `move-${drag.id}`,
        });
        break;
      }
      case 'trim-audio': {
        const track = drag.base.audio?.find((a) => a.id === drag.id);
        if (!track) break;
        const endT = snapT(track.start_ms + (drag.out0 - (track.in_ms ?? 0)) + dt);
        const out = Math.max((track.in_ms ?? 0) + 500, (track.in_ms ?? 0) + (endT - track.start_ms));
        const srcDur = ed.sourceDuration(track.source);
        const capped = srcDur ? Math.min(out, srcDur) : out;
        update(() => clampToTimeline({ ...drag.base, audio: (drag.base.audio ?? []).map((a) => (a.id === drag.id ? { ...a, out_ms: Math.round(capped) } : a)) }), {
          coalesce: `trim-${drag.id}`,
        });
        break;
      }
      case 'move-overlay': {
        const len = drag.end0 - drag.start0;
        const start = Math.max(0, Math.min(total - len, snapT(drag.start0 + dt, [drag.start0])));
        update(
          () => ({ ...drag.base, overlays: (drag.base.overlays ?? []).map((o) => (o.id === drag.id ? { ...o, start_ms: Math.round(start), end_ms: Math.round(start + len) } : o)) }),
          { coalesce: `move-${drag.id}` },
        );
        break;
      }
    }
  };

  const onUp = (e: ReactPointerEvent) => {
    if (drag?.kind === 'move-clip') {
      if (drag.moved && drag.over !== null) {
        const to = drag.over;
        update((p) => moveClip(p, drag.index, to));
        select({ kind: 'clip', index: to });
      } else {
        select({ kind: 'clip', index: drag.index });
        ed.seek(timeAt(e.clientX));
      }
    }
    setDrag(null);
    setSnapLine(null);
  };

  const step = STEPS.find((s) => s * px >= 64) ?? STEPS[STEPS.length - 1]!;
  const ticks: number[] = [];
  for (let t = 0; t <= total + PAD_END / px; t += step) ticks.push(t);

  const rows: { key: string; label: string; height: number }[] = [
    { key: 'ruler', label: '', height: ROW.ruler },
    { key: 'video', label: 'Video', height: ROW.video },
    { key: 'wave', label: 'Ton', height: ROW.wave },
    // Lanes from feature packages (timelineLanes.ts) sit under the clip's sound.
    ...lanes.map((l) => ({ key: `lane:${l.id}`, label: l.label, height: l.height })),
    { key: 'overlays', label: 'Einblendungen', height: ROW.overlays },
    { key: 'audio', label: 'Musik', height: ROW.audio },
    { key: 'subtitles', label: 'Untertitel', height: ROW.subtitles },
    { key: 'markers', label: 'Marker', height: ROW.markers },
  ];
  const top = (key: string) => rows.slice(0, rows.findIndex((r) => r.key === key)).reduce((sum, r) => sum + r.height, 0);
  const height = rows.reduce((sum, r) => sum + r.height, 0);

  const selectedMarker = selection?.kind === 'marker' ? project.markers?.find((m) => m.id === selection.id) : undefined;

  return (
    <div className="flex min-h-0 border-t border-line bg-surface-sunken select-none" aria-label="Zeitleiste">
      <div className="shrink-0 border-r border-line bg-surface" style={{ width: LABEL_W }}>
        {rows.map((r) => (
          <div key={r.key} className="flex items-center border-b border-line/60 px-2 text-micro font-medium text-muted" style={{ height: r.height }}>
            {r.label}
          </div>
        ))}
      </div>
      <div ref={scrollRef} className="relative min-w-0 flex-1 overflow-x-auto overflow-y-hidden" onPointerMove={onMove} onPointerUp={onUp} onPointerCancel={onUp}>
        <div className="relative" style={{ width, height }}>
          {/* Ruler */}
          <div
            className="absolute inset-x-0 cursor-col-resize border-b border-line bg-surface"
            style={{ top: 0, height: ROW.ruler }}
            onPointerDown={(e) => {
              begin(e, { kind: 'scrub' });
              ed.seek(timeAt(e.clientX));
            }}
          >
            {ticks.map((t) => (
              <div key={t} className="absolute top-0 h-full border-l border-line-strong/60 pl-1 font-mono text-[10px] leading-[22px] text-muted" style={{ left: t * px }}>
                {tickLabel(t, step)}
              </div>
            ))}
          </div>

          {/* Video clips */}
          {spans.map((s) => (
            <ClipBlock
              key={s.clip.id ?? s.index}
              span={s}
              px={px}
              top={top('video')}
              height={ROW.video}
              waveTop={top('wave')}
              waveHeight={ROW.wave}
              selected={selection?.kind === 'clip' && selection.index === s.index}
              dragging={drag?.kind === 'move-clip' && drag.moved && drag.index === s.index}
              readOnly={readOnly}
              onBody={(e) => begin(e, { kind: 'move-clip', index: s.index, x0: e.clientX, moved: false, over: null })}
              onTrim={(e, edge) => begin(e, { kind: 'trim', index: s.index, edge, x0: e.clientX, base: project, clip: s.clip, span: s })}
            />
          ))}
          {drag?.kind === 'move-clip' && drag.moved && drag.over !== null && (
            <DropIndicator x={(clipSpans(project).filter((s) => s.index !== drag.index)[drag.over - 1]?.end ?? 0) * px} top={top('video')} height={ROW.video} />
          )}

          {lanes.map((l) => (
            <l.component key={l.id} px={px} top={top(`lane:${l.id}`)} height={l.height} />
          ))}

          {/* Overlays */}
          {(project.overlays ?? []).map((o) => (
            <Block
              key={o.id}
              left={o.start_ms * px}
              width={(o.end_ms - o.start_ms) * px}
              top={top('overlays') + 2}
              height={ROW.overlays - 4}
              selected={selection?.kind === 'overlay' && selection.id === o.id}
              className="bg-primary/25 text-text"
              onPointerDown={(e) => {
                select({ kind: 'overlay', id: o.id! });
                begin(e, { kind: 'move-overlay', id: o.id!, x0: e.clientX, base: project, start0: o.start_ms, end0: o.end_ms });
              }}
            >
              {o.kind === 'text' ? (o.text?.text ?? 'Text') : o.kind === 'broll' ? 'B-Roll' : o.kind === 'image' ? 'Bild' : 'Video'}
            </Block>
          ))}

          {/* Music */}
          {(project.audio ?? []).map((a) => {
            const len = a.out_ms - (a.in_ms ?? 0);
            return (
              <Block
                key={a.id}
                left={a.start_ms * px}
                width={len * px}
                top={top('audio') + 2}
                height={ROW.audio - 4}
                selected={selection?.kind === 'audio' && selection.id === a.id}
                className="bg-success/25 text-text"
                onPointerDown={(e) => {
                  select({ kind: 'audio', id: a.id! });
                  begin(e, { kind: 'move-audio', id: a.id!, x0: e.clientX, base: project, start0: a.start_ms });
                }}
                right={
                  !readOnly && (
                    <span
                      className="absolute inset-y-0 right-0 w-1.5 cursor-ew-resize bg-success/60"
                      onPointerDown={(e) => begin(e, { kind: 'trim-audio', id: a.id!, x0: e.clientX, base: project, out0: a.out_ms })}
                    />
                  )
                }
              >
                {a.role === 'voice' ? 'Sprache' : a.role === 'sfx' ? 'Effekt' : 'Musik'}
                {a.duck ? ' · Ducking' : ''}
              </Block>
            );
          })}

          {/* Subtitles */}
          {(project.subtitles?.cues ?? []).map((c, i) => (
            <div
              key={i}
              title={c.text}
              className="absolute truncate rounded-[3px] bg-surface-raised px-1 text-[10px] leading-[16px] text-muted"
              style={{ left: c.start_ms * px, width: Math.max(2, (c.end_ms - c.start_ms) * px - 1), top: top('subtitles') + 2, height: ROW.subtitles - 4 }}
            >
              {c.text}
            </div>
          ))}

          {/* Markers */}
          {(project.markers ?? []).map((m) => {
            const color = MARKER_COLOR[m.kind];
            const status = m.status ?? 'pending';
            if (m.kind === 'beat' && !m.duration_ms) {
              // Beat grid: thin ticks, downbeats (score 1) taller and bolder.
              const down = (m.score ?? 0) >= 1;
              return (
                <div
                  key={m.id}
                  title={m.label ?? MARKER_LABEL.beat}
                  aria-hidden="true"
                  className="pointer-events-none absolute"
                  style={{ left: m.at_ms * px - (down ? 1 : 0.5), width: down ? 2 : 1, top: top('markers') + (down ? 2 : 8), height: ROW.markers - (down ? 4 : 12), background: color, opacity: down ? 0.9 : 0.45 }}
                />
              );
            }
            return (
              <button
                key={m.id}
                type="button"
                title={`${MARKER_LABEL[m.kind]}${m.label ? `: ${m.label}` : ''} · ${status === 'accepted' ? 'übernommen' : status === 'rejected' ? 'verworfen' : 'Vorschlag'}`}
                className={cn('absolute cursor-pointer rounded-[2px] border-0 p-0', status === 'rejected' && 'opacity-30')}
                style={{
                  left: m.at_ms * px - 3,
                  width: Math.max(6, (m.duration_ms ?? 0) * px),
                  top: top('markers') + 4,
                  height: ROW.markers - 8,
                  background: status === 'pending' ? 'transparent' : color,
                  boxShadow: `inset 0 0 0 1.5px ${color}`,
                  outline: selectedMarker?.id === m.id ? '2px solid var(--text)' : undefined,
                }}
                onPointerDown={(e) => e.stopPropagation()}
                onClick={() => {
                  select({ kind: 'marker', id: m.id! });
                  ed.seek(m.at_ms);
                }}
              />
            );
          })}
          {selectedMarker && !readOnly && (
            <div className="absolute z-10 flex gap-0.5 rounded-sm bg-surface p-0.5 shadow-overlay" style={{ left: selectedMarker.at_ms * px + 6, top: top('markers') - 26 }}>
              <button
                type="button"
                aria-label="Vorschlag übernehmen"
                title="Übernehmen"
                className="grid size-5 cursor-pointer place-items-center rounded-[3px] border-0 bg-transparent text-success hover:bg-surface-raised"
                onClick={() => update((p) => setMarkerStatus(p, selectedMarker.id!, 'accepted'))}
              >
                <Check className="size-3.5" />
              </button>
              <button
                type="button"
                aria-label="Vorschlag verwerfen"
                title="Verwerfen"
                className="grid size-5 cursor-pointer place-items-center rounded-[3px] border-0 bg-transparent text-danger hover:bg-surface-raised"
                onClick={() => update((p) => setMarkerStatus(p, selectedMarker.id!, 'rejected'))}
              >
                <X className="size-3.5" />
              </button>
            </div>
          )}

          {snapLine !== null && <div className="pointer-events-none absolute top-0 w-px bg-warning" style={{ left: snapLine * px, height }} />}
          <PlayheadLine px={px} height={height} />
        </div>
      </div>
    </div>
  );
}

function PlayheadLine({ px, height }: { px: number; height: number }) {
  const { clock } = useEditor();
  const t = usePlayhead(clock);
  return (
    <div className="pointer-events-none absolute top-0 z-20" style={{ left: t * px, height }}>
      <div className="absolute -left-[5px] top-0 size-0 border-x-[5px] border-t-[7px] border-x-transparent border-t-primary" />
      <div className="h-full w-px bg-primary" />
    </div>
  );
}

function DropIndicator({ x, top, height }: { x: number; top: number; height: number }) {
  return <div className="pointer-events-none absolute z-10 w-0.5 bg-primary" style={{ left: x - 1, top, height }} />;
}

function Block({
  left,
  width,
  top,
  height,
  selected,
  className,
  onPointerDown,
  children,
  right,
}: {
  left: number;
  width: number;
  top: number;
  height: number;
  selected: boolean;
  className?: string;
  onPointerDown: (e: ReactPointerEvent) => void;
  children: ReactNode;
  right?: ReactNode;
}) {
  return (
    <div
      className={cn('absolute cursor-grab truncate rounded-[3px] px-1.5 text-[10.5px] leading-none font-medium', className, selected && 'ring-2 ring-primary')}
      style={{ left, width: Math.max(4, width - 1), top, height, lineHeight: `${height}px` }}
      onPointerDown={onPointerDown}
    >
      {children}
      {right}
    </div>
  );
}

const ClipBlock = memo(function ClipBlock({
  span,
  px,
  top,
  height,
  waveTop,
  waveHeight,
  selected,
  dragging,
  readOnly,
  onBody,
  onTrim,
}: {
  span: ClipSpan;
  px: number;
  top: number;
  height: number;
  waveTop: number;
  waveHeight: number;
  selected: boolean;
  dragging: boolean;
  readOnly: boolean;
  onBody: (e: ReactPointerEvent) => void;
  onTrim: (e: ReactPointerEvent, edge: 'start' | 'end') => void;
}) {
  const left = span.start * px;
  const width = Math.max(6, (span.end - span.start) * px - 1);
  const crossfade = span.clip.transition_in?.kind === 'crossfade' ? (span.clip.transition_in.duration_ms ?? 0) * px : 0;
  return (
    <>
      <div
        className={cn(
          'absolute overflow-hidden rounded-[3px] border border-line-strong bg-surface-raised',
          readOnly ? 'cursor-default' : 'cursor-grab',
          selected && 'ring-2 ring-primary',
          dragging && 'opacity-50',
        )}
        style={{ left, width, top: top + 2, height: height - 4 }}
        onPointerDown={onBody}
        title={`${formatDuration(span.end - span.start)}${(span.clip.speed ?? 1) !== 1 ? ` · ${span.clip.speed}×` : ''}`}
      >
        <Thumbs clip={span.clip} width={width} height={height - 4} />
        {crossfade > 0 && <div className="absolute inset-y-0 left-0 bg-gradient-to-r from-black/50 to-transparent" style={{ width: crossfade }} />}
        {!readOnly && (
          <>
            <span className="absolute inset-y-0 left-0 w-2 cursor-ew-resize bg-primary/0 hover:bg-primary/70" onPointerDown={(e) => onTrim(e, 'start')} aria-hidden="true" />
            <span className="absolute inset-y-0 right-0 w-2 cursor-ew-resize bg-primary/0 hover:bg-primary/70" onPointerDown={(e) => onTrim(e, 'end')} aria-hidden="true" />
          </>
        )}
      </div>
      <Wave clip={span.clip} left={left} width={width} top={waveTop + 2} height={waveHeight - 4} />
    </>
  );
});

// ---------------------------------------------------------------------------------------------------------
// Thumbnails and waveform
// ---------------------------------------------------------------------------------------------------------

const frameCache = new Map<string, string | null>();
const THUMB_W = 72;

function usePath(source: MediaSource): string | null {
  const { resolve } = useEditor();
  const [path, setPath] = useState<string | null>(null);
  const key = sourceKey(source);
  useEffect(() => {
    let current = true;
    resolve(source)
      .then((p) => current && setPath(p))
      .catch(() => current && setPath(null));
    return () => {
      current = false;
    };
    // The source object changes identity on every edit; its key does not.
  }, [key, resolve]);
  return path;
}

function Thumbs({ clip, width, height }: { clip: Clip; width: number; height: number }) {
  const { trust } = useEditor();
  const path = usePath(clip.source);
  const count = Math.min(40, Math.max(1, Math.ceil(width / THUMB_W)));
  const len = clip.out_ms - clip.in_ms;
  // Quantised source times so zooming reuses earlier frames.
  const times = useMemo(() => Array.from({ length: count }, (_, i) => Math.round((clip.in_ms + ((i + 0.5) * len) / count) / 250) * 250), [count, clip.in_ms, len]);
  const [urls, setUrls] = useState<(string | null)[]>([]);

  useEffect(() => {
    if (!path) return;
    const missing = times.filter((t) => !frameCache.has(`${path}@${t}`));
    const fill = () => setUrls(times.map((t) => frameCache.get(`${path}@${t}`) ?? null));
    if (missing.length === 0) return fill();
    let current = true;
    const timer = setTimeout(() => {
      engineMedia
        .frames(path, missing, trust, 120)
        .then((res) => {
          missing.forEach((t, i) => frameCache.set(`${path}@${t}`, res[i] ? convertFileSrc(res[i]!) : null));
          if (current) fill();
        })
        .catch(() => undefined);
    }, 150);
    fill();
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [path, times, trust]);

  return (
    <div className="pointer-events-none absolute inset-0 flex">
      {times.map((t, i) => (
        <div key={t} className="h-full shrink-0 overflow-hidden" style={{ width: width / count }}>
          {urls[i] && <img src={urls[i]!} alt="" className="h-full w-full object-cover opacity-80" style={{ height }} draggable={false} />}
        </div>
      ))}
    </div>
  );
}

function Wave({ clip, left, width, top, height }: { clip: Clip; left: number; width: number; top: number; height: number }) {
  const { analysisFor } = useEditor();
  const energy = analysisFor(clip.source)?.energy;
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current;
    if (!canvas || !energy) return;
    const ratio = window.devicePixelRatio || 1;
    canvas.width = Math.max(1, Math.floor(width * ratio));
    canvas.height = Math.max(1, Math.floor(height * ratio));
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.fillStyle = getComputedStyle(canvas).color;
    const len = clip.out_ms - clip.in_ms;
    const mid = canvas.height / 2;
    for (let x = 0; x < canvas.width; x++) {
      const ms = clip.in_ms + (x / canvas.width) * len;
      const v = energy.normalized[Math.floor(ms / energy.hop_ms)] ?? 0;
      const h = Math.max(1, v * mid * (clip.volume ?? 1));
      ctx.fillRect(x, mid - h, 1, h * 2);
    }
  }, [energy, clip.in_ms, clip.out_ms, clip.volume, width, height]);
  return (
    <canvas
      ref={ref}
      aria-hidden="true"
      className="pointer-events-none absolute rounded-[3px] bg-surface text-primary/70"
      style={{ left, width, top, height }}
    />
  );
}
