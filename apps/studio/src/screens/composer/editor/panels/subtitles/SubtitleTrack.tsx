/**
 * The subtitle row of the timeline: one block per cue. Drag a cue's edges to change its timing, drag the
 * block to move it (both stay between the neighbours), click to select it and jump there.
 */
import { cn } from '@fanout/ui/cn';
import { useRef, type PointerEvent as ReactPointerEvent } from 'react';
import type { Cue } from '../../../../../lib/project';
import { useEditor } from '../../EditorContext';
import { retimeCue } from './cues';
import { cueSelection, useSelectedCue } from './state';

type Drag = { index: number; mode: 'start' | 'end' | 'move'; x0: number; cues: Cue[]; moved: boolean };

export function SubtitleTrack({ px, top, height }: { px: number; top: number; height: number }) {
  const ed = useEditor();
  const cues = ed.project.subtitles?.cues ?? [];
  const selected = useSelectedCue();
  const drag = useRef<Drag | null>(null);

  const begin = (e: ReactPointerEvent, index: number, mode: Drag['mode']) => {
    e.stopPropagation();
    if (e.button !== 0) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    drag.current = { index, mode, x0: e.clientX, cues, moved: false };
  };

  const move = (e: ReactPointerEvent) => {
    const d = drag.current;
    if (!d || ed.readOnly) return;
    const dt = (e.clientX - d.x0) / px;
    if (!d.moved && Math.abs(e.clientX - d.x0) < 3) return;
    d.moved = true;
    const c = d.cues[d.index]!;
    const [start, end] = d.mode === 'start' ? [c.start_ms + dt, c.end_ms] : d.mode === 'end' ? [c.start_ms, c.end_ms + dt] : [c.start_ms + dt, c.end_ms + dt];
    if (d.mode === 'move') {
      // Keep the length: clamp the shift to the free space between the neighbours.
      const prevEnd = d.cues[d.index - 1]?.end_ms ?? 0;
      const nextStart = d.cues[d.index + 1]?.start_ms ?? Number.POSITIVE_INFINITY;
      const shift = Math.min(Math.max(dt, prevEnd - c.start_ms), nextStart - c.end_ms);
      ed.update((p) => withCues(p, retimeCue(d.cues, d.index, c.start_ms + shift, c.end_ms + shift)), { coalesce: `cue-${d.index}` });
    } else {
      ed.update((p) => withCues(p, retimeCue(d.cues, d.index, start, end)), { coalesce: `cue-${d.index}` });
    }
  };

  const end = () => {
    const d = drag.current;
    drag.current = null;
    if (d && !d.moved) {
      cueSelection.set(d.index);
      ed.seek(d.cues[d.index]!.start_ms);
    }
  };

  return (
    <>
      {cues.map((c, i) => {
        const w = Math.max(3, (c.end_ms - c.start_ms) * px - 1);
        return (
          <div
            key={i}
            title={c.text}
            className={cn(
              'absolute truncate rounded-[3px] bg-surface-raised px-1 text-[10px] leading-[16px] text-muted',
              !ed.readOnly && 'cursor-grab',
              selected === i && 'bg-primary/25 text-text ring-1 ring-primary',
            )}
            style={{ left: c.start_ms * px, width: w, top: top + 2, height: height - 4 }}
            onPointerDown={(e) => begin(e, i, 'move')}
            onPointerMove={move}
            onPointerUp={end}
            onPointerCancel={end}
          >
            {c.text}
            {!ed.readOnly && w > 12 && (
              <>
                <span className="absolute inset-y-0 left-0 w-1.5 cursor-ew-resize hover:bg-primary/60" onPointerDown={(e) => begin(e, i, 'start')} onPointerMove={move} onPointerUp={end} />
                <span className="absolute inset-y-0 right-0 w-1.5 cursor-ew-resize hover:bg-primary/60" onPointerDown={(e) => begin(e, i, 'end')} onPointerMove={move} onPointerUp={end} />
              </>
            )}
          </div>
        );
      })}
    </>
  );
}

function withCues<P extends { subtitles?: { cues?: Cue[] } | null }>(p: P, cues: Cue[]): P {
  return { ...p, subtitles: { ...(p.subtitles ?? {}), cues } };
}
