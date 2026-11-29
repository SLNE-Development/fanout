/**
 * Timeline lane "Zoom": the zoom curve of every clip with draggable keyframes (left/right = time, up/down =
 * strength, double-click = delete) and small ticks where the reframe crop has keyframes.
 */
import { useRef, type PointerEvent as ReactPointerEvent } from 'react';
import { MAX_ZOOM, type Clip, type Project, type ZoomKeyframe } from '../../../../../lib/project';
import { useEditor } from '../../EditorContext';
import { clipSpans, timelineTimeOf, type ClipSpan } from '../../ops';
import type { TimelineLaneProps } from '../../timelineLanes';
import { clamp, round4, zoomAt } from './keyframes';

/** Scale shown at the top of the lane. */
const LANE_MAX = 1.6;

type Drag = { clip: number; key: number; x0: number; y0: number; at0: number; scale0: number; base: Project };

export function setZoomKey(p: Project, clipIndex: number, keyIndex: number, patch: Partial<ZoomKeyframe>): Project {
  const clip = p.video?.[clipIndex];
  const keys = clip?.zoom;
  if (!clip || !keys?.[keyIndex]) return p;
  const lo = keyIndex > 0 ? keys[keyIndex - 1]!.at_ms + 1 : clip.in_ms;
  const hi = keyIndex < keys.length - 1 ? keys[keyIndex + 1]!.at_ms - 1 : clip.out_ms;
  const k = { ...keys[keyIndex]!, ...patch };
  k.at_ms = Math.round(clamp(k.at_ms, lo, Math.max(lo, hi)));
  k.scale = round4(clamp(k.scale, 1, MAX_ZOOM));
  const zoom = keys.map((x, i) => (i === keyIndex ? k : x));
  const video = [...(p.video ?? [])];
  video[clipIndex] = { ...clip, zoom };
  return { ...p, video };
}

export function removeZoomKey(p: Project, clipIndex: number, keyIndex: number): Project {
  const clip = p.video?.[clipIndex];
  if (!clip?.zoom) return p;
  const zoom = clip.zoom.filter((_, i) => i !== keyIndex);
  const video = [...(p.video ?? [])];
  const next: Clip = { ...clip, zoom };
  if (!zoom.length) delete next.zoom;
  video[clipIndex] = next;
  return { ...p, video };
}

export function ZoomLane({ px, top, height }: TimelineLaneProps) {
  const { project, update, readOnly, seek } = useEditor();
  const drag = useRef<Drag | null>(null);
  const spans = clipSpans(project);
  const yOf = (scale: number) => top + height - 5 - (clamp(scale, 1, LANE_MAX) - 1) / (LANE_MAX - 1) * (height - 10);

  const onDown = (e: ReactPointerEvent, s: ClipSpan, key: number) => {
    e.stopPropagation();
    const k = s.clip.zoom![key]!;
    const at = timelineTimeOf(s, k.at_ms);
    if (at !== null) seek(at);
    if (readOnly) return;
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    drag.current = { clip: s.index, key, x0: e.clientX, y0: e.clientY, at0: k.at_ms, scale0: k.scale, base: project };
  };
  const onMove = (e: ReactPointerEvent) => {
    const d = drag.current;
    if (!d) return;
    const clip = d.base.video?.[d.clip];
    const speed = clip?.speed ?? 1;
    const at = d.at0 + ((e.clientX - d.x0) / px) * speed;
    const scale = d.scale0 + (-(e.clientY - d.y0) / (height - 10)) * (LANE_MAX - 1);
    update(() => setZoomKey(d.base, d.clip, d.key, { at_ms: at, scale }), { coalesce: `zoom-${clip?.id ?? d.clip}-${d.key}` });
  };
  const onUp = () => {
    drag.current = null;
  };

  return (
    <>
      <div className="pointer-events-none absolute inset-x-0 border-b border-line/60" style={{ top, height }} aria-hidden="true" />
      {spans.map((s) => {
        const zoom = s.clip.zoom ?? [];
        const crop = s.clip.crop ?? [];
        if (!zoom.length && !crop.length) return null;
        // Curve sampled every ~4 px.
        const w = (s.end - s.start) * px;
        const steps = Math.max(2, Math.min(400, Math.round(w / 4)));
        const points: string[] = [];
        for (let i = 0; i <= steps; i++) {
          const tl = s.start + ((s.end - s.start) * i) / steps;
          const src = s.clip.in_ms + (tl - s.start) * (s.clip.speed ?? 1);
          points.push(`${(tl * px).toFixed(1)},${yOf(zoomAt(zoom, src).scale).toFixed(1)}`);
        }
        return (
          <div key={s.clip.id ?? s.index}>
            {zoom.length > 0 && (
              <svg className="pointer-events-none absolute left-0 overflow-visible text-primary" style={{ top: 0, width: 1, height: 1 }} aria-hidden="true">
                <polyline points={points.join(' ')} fill="none" stroke="currentColor" strokeWidth={1.5} />
              </svg>
            )}
            {crop.map((k, i) => {
              const at = timelineTimeOf(s, k.at_ms);
              return at === null ? null : (
                <span
                  key={`c${i}`}
                  className="pointer-events-none absolute w-px bg-warning"
                  style={{ left: at * px, top: top + height - 6, height: 5 }}
                  title="Ausschnitt"
                  aria-hidden="true"
                />
              );
            })}
            {zoom.map((k, i) => {
              const at = timelineTimeOf(s, k.at_ms);
              if (at === null) return null;
              return (
                <button
                  key={`z${i}`}
                  type="button"
                  aria-label={`Zoom-Punkt ${Math.round((k.scale - 1) * 100)} %`}
                  title={`Zoom ${k.scale.toLocaleString('de-DE', { maximumFractionDigits: 2 })}× · ziehen: links/rechts verschiebt, hoch/runter ändert die Stärke · Doppelklick löscht`}
                  className="absolute z-10 size-2.5 -translate-x-1/2 -translate-y-1/2 rotate-45 cursor-grab border border-surface bg-primary p-0"
                  style={{ left: at * px, top: yOf(k.scale) }}
                  onPointerDown={(e) => onDown(e, s, i)}
                  onPointerMove={onMove}
                  onPointerUp={onUp}
                  onPointerCancel={onUp}
                  onDoubleClick={(e) => {
                    e.stopPropagation();
                    if (!readOnly) update((p) => removeZoomKey(p, s.index, i));
                  }}
                />
              );
            })}
          </div>
        );
      })}
    </>
  );
}
