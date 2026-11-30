/**
 * Width of the editor's tool column: draggable between the preview/timeline and the panels, kept per computer.
 */
import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type RefObject } from 'react';

const KEY = 'fanout.editor.panelWidth';
export const PANEL_MIN = 300;
export const PANEL_MAX = 640;
export const PANEL_DEFAULT = 360;
/** The preview and timeline keep at least this much room next to the panel. */
const MAIN_MIN = 420;

export const clampPanel = (w: number, total = Infinity) => Math.round(Math.max(PANEL_MIN, Math.min(PANEL_MAX, total - MAIN_MIN, w)));

function stored(): number {
  try {
    const v = Number(localStorage.getItem(KEY));
    return Number.isFinite(v) && v > 0 ? clampPanel(v) : PANEL_DEFAULT;
  } catch {
    return PANEL_DEFAULT;
  }
}

/** Panel width plus the props of the separator that drags it (pointer and arrow keys). */
export function usePanelWidth(container: RefObject<HTMLElement | null>) {
  const [width, setWidth] = useState(stored);
  const drag = useRef<{ x: number; width: number } | null>(null);
  const total = () => container.current?.clientWidth ?? Infinity;

  useEffect(() => {
    try {
      localStorage.setItem(KEY, String(width));
    } catch {
      // Only a convenience.
    }
  }, [width]);

  const onPointerDown = useCallback(
    (e: PointerEvent<HTMLDivElement>) => {
      e.preventDefault();
      e.currentTarget.setPointerCapture(e.pointerId);
      drag.current = { x: e.clientX, width };
    },
    [width],
  );
  const onPointerMove = useCallback((e: PointerEvent<HTMLDivElement>) => {
    if (!drag.current) return;
    // The panel sits on the right: dragging left makes it wider.
    setWidth(clampPanel(drag.current.width + drag.current.x - e.clientX, total()));
  }, []);
  const onPointerUp = useCallback(() => {
    drag.current = null;
  }, []);
  const onKeyDown = useCallback((e: KeyboardEvent<HTMLDivElement>) => {
    const step = e.shiftKey ? 64 : 16;
    if (e.key === 'ArrowLeft') setWidth((w) => clampPanel(w + step, total()));
    else if (e.key === 'ArrowRight') setWidth((w) => clampPanel(w - step, total()));
    else if (e.key === 'Home') setWidth(PANEL_DEFAULT);
    else return;
    e.preventDefault();
  }, []);

  return {
    width,
    separator: {
      role: 'separator',
      'aria-orientation': 'vertical' as const,
      'aria-label': 'Breite der Werkzeuge ändern',
      'aria-valuemin': PANEL_MIN,
      'aria-valuemax': PANEL_MAX,
      'aria-valuenow': width,
      tabIndex: 0,
      title: 'Ziehen, um die Werkzeugleiste breiter oder schmaler zu machen (Pos1: Standard)',
      onPointerDown,
      onPointerMove,
      onPointerUp,
      onPointerCancel: onPointerUp,
      onKeyDown,
      onDoubleClick: () => setWidth(PANEL_DEFAULT),
    },
  };
}
