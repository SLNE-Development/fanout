/**
 * Preview layer for reframe and zoom: positions the live `<video>` so it shows exactly what the renderer will
 * produce (crop window scaled to cover the canvas, then the zoom window), and – in "Ausschnitt bearbeiten" mode –
 * shows the whole frame with a draggable crop window that sets a keyframe at the playhead.
 */
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import type { Clip, Project } from '../../../../../lib/project';
import { useEditor, usePlayhead } from '../../EditorContext';
import { sourceTime, spanAt } from '../../ops';
import type { PreviewLayerProps } from '../../previewLayers';
import { useEffectsUi } from './effectsUi';
import { clamp, containRect, cropAt, cropSize, hasFraming, previewRect, round4, upsertKey, zoomAt } from './keyframes';

export function FramingLayer({ playback }: PreviewLayerProps) {
  const { project, clock } = useEditor();
  const ui = useEffectsUi();
  const projectRef = useRef(project);
  projectRef.current = project;
  const [aspect, setAspect] = useState(0);

  useEffect(() => {
    const v = playback.videoRef.current;
    if (!v) return;
    let applied = false;
    const apply = () => {
      const p = projectRef.current;
      const t = clock.get();
      const span = spanAt(p, t);
      const a = v.videoWidth && v.videoHeight ? v.videoWidth / v.videoHeight : 0;
      setAspect(a);
      if (!span || !a || ui.editCrop || !hasFraming(span.clip)) {
        if (applied) v.style.cssText = '';
        applied = false;
        return;
      }
      const src = sourceTime(span.clip, t - span.start);
      const r = previewRect(a, p.canvas.width / p.canvas.height, cropAt(span.clip.crop, src), zoomAt(span.clip.zoom, src));
      v.style.cssText = `position:absolute;left:${r.x * 100}%;top:${r.y * 100}%;width:${r.w * 100}%;height:${r.h * 100}%;max-width:none;max-height:none;object-fit:fill;`;
      applied = true;
    };
    apply();
    const unsubscribe = clock.subscribe(apply);
    v.addEventListener('loadeddata', apply);
    v.addEventListener('seeked', apply);
    return () => {
      unsubscribe();
      v.removeEventListener('loadeddata', apply);
      v.removeEventListener('seeked', apply);
      if (applied) v.style.cssText = '';
    };
  }, [playback.videoRef, clock, project, ui.editCrop]);

  if (!ui.editCrop || !aspect) return null;
  return <CropEditor aspect={aspect} />;
}

/** Inserts (or moves) the crop keyframe at source time `at` of the clip at `index`. */
export function setCropAt(p: Project, index: number, at: number, x: number, y: number, size: { w: number; h: number }): Project {
  const clip = p.video?.[index];
  if (!clip) return p;
  const frame = 1000 / (p.canvas.fps || 30);
  const w = clip.crop?.[0]?.w ?? size.w;
  const h = clip.crop?.[0]?.h ?? size.h;
  const key = { at_ms: Math.round(clamp(at, clip.in_ms, clip.out_ms)), x: round4(clamp(x, 0, 1 - w)), y: round4(clamp(y, 0, 1 - h)), w, h };
  const next: Clip = { ...clip, crop: upsertKey(clip.crop, key, frame) };
  const video = [...(p.video ?? [])];
  video[index] = next;
  return { ...p, video };
}

function CropEditor({ aspect }: { aspect: number }) {
  const { project, clock, update, readOnly } = useEditor();
  const t = usePlayhead(clock);
  const boxRef = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x0: number; y0: number; cx: number; cy: number; index: number; at: number; clipId?: string } | null>(null);
  const span = spanAt(project, t);
  if (!span) return null;
  const canvasAspect = project.canvas.width / project.canvas.height;
  const size = span.clip.crop?.[0] ?? cropSize(aspect, canvasAspect);
  const src = sourceTime(span.clip, t - span.start);
  const crop = cropAt(span.clip.crop, src) ?? { x: (1 - size.w) / 2, y: (1 - size.h) / 2, w: size.w, h: size.h };
  const frame = containRect(aspect, canvasAspect);
  const rect = { x: frame.x + crop.x * frame.w, y: frame.y + crop.y * frame.h, w: crop.w * frame.w, h: crop.h * frame.h };
  const hasKeyHere = (span.clip.crop ?? []).some((k) => Math.abs(k.at_ms - src) <= 1000 / (project.canvas.fps || 30));

  const onDown = (e: ReactPointerEvent) => {
    if (readOnly) return;
    e.stopPropagation();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    drag.current = { x0: e.clientX, y0: e.clientY, cx: crop.x, cy: crop.y, index: span.index, at: src, clipId: span.clip.id };
  };
  const onMove = (e: ReactPointerEvent) => {
    const d = drag.current;
    const box = boxRef.current?.getBoundingClientRect();
    if (!d || !box) return;
    const dx = (e.clientX - d.x0) / (frame.w * box.width);
    const dy = (e.clientY - d.y0) / (frame.h * box.height);
    update((p) => setCropAt(p, d.index, d.at, d.cx + dx, d.cy + dy, size), { coalesce: `crop-${d.clipId ?? d.index}` });
  };
  const onUp = () => {
    drag.current = null;
  };

  return (
    <div ref={boxRef} className="absolute inset-0 z-10">
      <div
        role="slider"
        aria-label="Bildausschnitt verschieben"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(crop.x * 100)}
        tabIndex={0}
        title="Ziehen, um den Ausschnitt an dieser Stelle festzulegen"
        className={`absolute rounded-[2px] border-2 border-primary ${readOnly ? '' : 'cursor-move'}`}
        style={{
          left: `${rect.x * 100}%`,
          top: `${rect.y * 100}%`,
          width: `${rect.w * 100}%`,
          height: `${rect.h * 100}%`,
          boxShadow: '0 0 0 9999px rgb(0 0 0 / 0.55)',
        }}
        onPointerDown={onDown}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerCancel={onUp}
        onKeyDown={(e) => {
          if (readOnly || (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight' && e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return;
          e.preventDefault();
          e.stopPropagation();
          const step = e.shiftKey ? 0.05 : 0.01;
          const dx = e.key === 'ArrowLeft' ? -step : e.key === 'ArrowRight' ? step : 0;
          const dy = e.key === 'ArrowUp' ? -step : e.key === 'ArrowDown' ? step : 0;
          update((p) => setCropAt(p, span.index, src, crop.x + dx, crop.y + dy, size), { coalesce: `crop-${span.clip.id ?? span.index}` });
        }}
      >
        <span className="absolute top-1 left-1 rounded-[2px] bg-black/60 px-1 text-[10px] leading-tight text-white">{hasKeyHere ? 'Ausschnitt hier festgelegt' : 'Ausschnitt'}</span>
      </div>
    </div>
  );
}
