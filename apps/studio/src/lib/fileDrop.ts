import { getCurrentWebview } from '@tauri-apps/api/webview';
import { useEffect, useRef, useState } from 'react';

/**
 * Files dragged from the OS onto the window. Tauri intercepts native file drops and hands us the paths
 * (HTML drop events never see real file paths). Returns whether files are currently hovering the window.
 */
export function useFileDrop(onDrop: (paths: string[]) => void, enabled = true): boolean {
  const [over, setOver] = useState(false);
  const handler = useRef(onDrop);
  handler.current = onDrop;

  useEffect(() => {
    if (!enabled) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        if (payload.type === 'enter' || payload.type === 'over') setOver(true);
        else if (payload.type === 'leave') setOver(false);
        else if (payload.type === 'drop') {
          setOver(false);
          if (payload.paths.length > 0) handler.current(payload.paths);
        }
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {
        // Not running inside Tauri (plain browser preview) – drag & drop is simply unavailable.
      });
    return () => {
      disposed = true;
      unlisten?.();
      setOver(false);
    };
  }, [enabled]);

  return over;
}
