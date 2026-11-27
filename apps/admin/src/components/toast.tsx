import { cn } from '@fanout/ui/cn';
import { CircleAlert, CircleCheck, X } from 'lucide-react';
import { createContext, type ReactNode, useCallback, useContext, useMemo, useRef, useState } from 'react';
import { errorMessage } from '../api';

type Toast = { id: number; tone: 'success' | 'error'; message: string };

type ToastApi = {
  success: (message: string) => void;
  error: (errorOrMessage: unknown) => void;
};

const ToastContext = createContext<ToastApi | null>(null);

/** Transient notices in the lower right corner, announced to screen readers. */
export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const nextId = useRef(1);

  const dismiss = useCallback((id: number) => setToasts((all) => all.filter((t) => t.id !== id)), []);

  const push = useCallback(
    (tone: Toast['tone'], message: string) => {
      const id = nextId.current++;
      setToasts((all) => [...all.slice(-3), { id, tone, message }]);
      window.setTimeout(() => dismiss(id), tone === 'error' ? 8000 : 4000);
    },
    [dismiss],
  );

  const api = useMemo<ToastApi>(
    () => ({
      success: (message) => push('success', message),
      error: (value) => push('error', typeof value === 'string' ? value : errorMessage(value)),
    }),
    [push],
  );

  return (
    <ToastContext.Provider value={api}>
      {children}
      <div aria-live="polite" role="status" className="pointer-events-none fixed right-4 bottom-4 z-[60] flex w-[360px] max-w-[calc(100vw-32px)] flex-col gap-2">
        {toasts.map((t) => (
          <div
            key={t.id}
            className={cn(
              'pointer-events-auto flex items-start gap-2.5 rounded-md border bg-surface-raised px-3 py-2.5 text-[12.5px] shadow-overlay',
              t.tone === 'error' ? 'border-danger/60' : 'border-line',
            )}
          >
            {t.tone === 'error' ? (
              <CircleAlert aria-hidden="true" className="mt-px size-4 shrink-0 text-danger" />
            ) : (
              <CircleCheck aria-hidden="true" className="mt-px size-4 shrink-0 text-success" />
            )}
            <span className="min-w-0 flex-1">{t.message}</span>
            <button
              type="button"
              aria-label="Hinweis schließen"
              onClick={() => dismiss(t.id)}
              className="-m-1 grid size-6 shrink-0 cursor-pointer place-items-center rounded-sm text-muted hover:bg-surface hover:text-text"
            >
              <X className="size-3.5" />
            </button>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast(): ToastApi {
  const ctx = useContext(ToastContext);
  if (!ctx) throw new Error('useToast outside ToastProvider');
  return ctx;
}
