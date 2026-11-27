import { getCurrentWindow } from '@tauri-apps/api/window';
import { Copy, Minus, Square, X } from 'lucide-react';
import { useEffect, useState } from 'react';
import { cn } from '@fanout/ui/cn';

/** Minimise, maximise/restore and close – the window has no system title bar (`decorations: false`). */
export function WindowControls() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = getCurrentWindow();
    let unlisten: (() => void) | undefined;
    const sync = () => void win.isMaximized().then(setMaximized);
    sync();
    void win.onResized(sync).then((fn) => {
      unlisten = fn;
    });
    return () => unlisten?.();
  }, []);

  const button = 'grid h-10 w-[46px] cursor-default place-items-center text-muted transition-colors hover:bg-surface-raised hover:text-text [&_svg]:size-4';

  return (
    <div className="-my-px ml-1 flex self-stretch">
      <button type="button" aria-label="Minimieren" className={button} onClick={() => void getCurrentWindow().minimize()}>
        <Minus strokeWidth={1.5} />
      </button>
      <button
        type="button"
        aria-label={maximized ? 'Wiederherstellen' : 'Maximieren'}
        className={button}
        onClick={() => void getCurrentWindow().toggleMaximize()}
      >
        {maximized ? <Copy strokeWidth={1.5} className="!size-3.5 -scale-x-100" /> : <Square strokeWidth={1.5} className="!size-3.5" />}
      </button>
      <button
        type="button"
        aria-label="Schließen"
        className={cn(button, 'hover:bg-[#c42b1c] hover:text-white')}
        onClick={() => void getCurrentWindow().close()}
      >
        <X strokeWidth={1.5} />
      </button>
    </div>
  );
}
