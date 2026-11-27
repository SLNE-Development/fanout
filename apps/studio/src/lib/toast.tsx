import { cn } from '@fanout/ui/cn';
import { CircleAlert, CircleCheck, Info, X } from 'lucide-react';
import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from 'react';
import { errorMessage } from './hub';

type Tone = 'success' | 'error' | 'info';
type Toast = { id: number; tone: Tone; title: string; description?: string };
type ToastApi = {
  toast: (t: { tone?: Tone; title: string; description?: string }) => void;
  /** Shows a Hub/local error with a title. */
  fail: (title: string, err: unknown) => void;
};

const ToastContext = createContext<ToastApi | null>(null);

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const next = useRef(1);

  const dismiss = useCallback((id: number) => setToasts((list) => list.filter((t) => t.id !== id)), []);

  const toast = useCallback<ToastApi['toast']>(
    ({ tone = 'info', title, description }) => {
      const id = next.current++;
      setToasts((list) => [...list.slice(-3), { id, tone, title, description }]);
      setTimeout(() => dismiss(id), tone === 'error' ? 8000 : 4000);
    },
    [dismiss],
  );

  const api = useMemo<ToastApi>(
    () => ({ toast, fail: (title, err) => toast({ tone: 'error', title, description: errorMessage(err) }) }),
    [toast],
  );

  return (
    <ToastContext.Provider value={api}>
      {children}
      <div aria-live="polite" className="pointer-events-none fixed right-4 bottom-4 z-[60] flex w-[360px] flex-col gap-2">
        {toasts.map((t) => {
          const Icon = t.tone === 'success' ? CircleCheck : t.tone === 'error' ? CircleAlert : Info;
          return (
            <div
              key={t.id}
              role={t.tone === 'error' ? 'alert' : 'status'}
              className="pointer-events-auto flex items-start gap-2.5 rounded-md border border-line bg-surface px-3 py-2.5 shadow-overlay"
            >
              <Icon
                aria-hidden="true"
                className={cn('mt-0.5 size-4 shrink-0', t.tone === 'success' && 'text-success', t.tone === 'error' && 'text-danger', t.tone === 'info' && 'text-primary')}
              />
              <div className="min-w-0 flex-1">
                <p className="text-[12.5px] font-semibold">{t.title}</p>
                {t.description && <p className="mt-0.5 text-xs break-words text-muted">{t.description}</p>}
              </div>
              <button
                type="button"
                aria-label="Meldung schließen"
                onClick={() => dismiss(t.id)}
                className="grid size-5 cursor-pointer place-items-center rounded-sm text-muted hover:bg-surface-raised"
              >
                <X className="size-3.5" />
              </button>
            </div>
          );
        })}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast(): ToastApi {
  const ctx = useContext(ToastContext);
  if (!ctx) throw new Error('useToast outside ToastProvider');
  return ctx;
}
