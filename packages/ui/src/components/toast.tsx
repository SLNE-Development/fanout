import { CircleAlert, CircleCheck, Info, X } from 'lucide-react';
import { createContext, type ReactNode, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { cn } from '../cn';
import { formatError } from '../errors';

export type ToastTone = 'success' | 'error' | 'info';

export type ToastOptions = {
  tone?: ToastTone;
  title: string;
  description?: string;
  /** Milliseconds until it closes on its own; defaults to 4 s, 8 s for errors. `Infinity` keeps it open. */
  duration?: number;
  action?: { label: string; onClick: () => void };
};

type ToastEntry = ToastOptions & { id: number; tone: ToastTone };

export type ToastApi = {
  /** Shows a toast and returns its id. */
  toast: (options: ToastOptions) => number;
  success: (title: string, description?: string) => number;
  info: (title: string, description?: string) => number;
  /**
   * `error(err)` shows the error's message as title; `error('Speichern fehlgeschlagen', err)` uses a title and the
   * message as description.
   */
  error: (titleOrError: unknown, error?: unknown) => number;
  /** Alias of `error(title, err)`. */
  fail: (title: string, error: unknown) => number;
  dismiss: (id: number) => void;
};

export type ToastPlacement = 'bottom-center' | 'bottom-right' | 'bottom-left' | 'top-center' | 'top-right';

const ToastContext = createContext<ToastApi | null>(null);

const PLACEMENT: Record<ToastPlacement, string> = {
  'bottom-center': 'left-1/2 -translate-x-1/2 flex-col-reverse',
  'bottom-right': 'right-4 flex-col-reverse',
  'bottom-left': 'left-4 flex-col-reverse',
  'top-center': 'left-1/2 -translate-x-1/2 flex-col',
  'top-right': 'right-4 flex-col',
};

/**
 * Transient notices. Errors are announced as alerts, the rest politely. Timers pause while the pointer is over a
 * toast or focus is inside it.
 *
 * The default placement is bottom-center so toasts never cover the action buttons that sit in the lower right corner
 * of sheets and footers; `placement` and `offset` (px from that edge) move them.
 */
export function ToastProvider({
  children,
  placement = 'bottom-center',
  offset = 16,
  max = 4,
}: {
  children: ReactNode;
  placement?: ToastPlacement;
  offset?: number;
  max?: number;
}) {
  const [toasts, setToasts] = useState<ToastEntry[]>([]);
  const nextId = useRef(1);

  const dismiss = useCallback((id: number) => setToasts((all) => all.filter((t) => t.id !== id)), []);

  const toast = useCallback(
    (options: ToastOptions) => {
      const id = nextId.current++;
      setToasts((all) => [...all.slice(-(max - 1)), { ...options, tone: options.tone ?? 'info', id }]);
      return id;
    },
    [max],
  );

  const api = useMemo<ToastApi>(() => {
    const error = (titleOrError: unknown, err?: unknown) =>
      err === undefined
        ? toast({ tone: 'error', title: formatError(titleOrError) })
        : toast({ tone: 'error', title: formatError(titleOrError), description: formatError(err) });
    return {
      toast,
      success: (title, description) => toast({ tone: 'success', title, description }),
      info: (title, description) => toast({ tone: 'info', title, description }),
      error,
      fail: (title, err) => error(title, err),
      dismiss,
    };
  }, [toast, dismiss]);

  const top = placement.startsWith('top');

  return (
    <ToastContext.Provider value={api}>
      {children}
      <div
        className={cn('pointer-events-none fixed z-[60] flex w-[360px] max-w-[calc(100vw-32px)] gap-2', PLACEMENT[placement])}
        style={top ? { top: offset } : { bottom: offset }}
      >
        {toasts.map((t) => (
          <ToastItem key={t.id} toast={t} onDismiss={() => dismiss(t.id)} />
        ))}
      </div>
    </ToastContext.Provider>
  );
}

function ToastItem({ toast, onDismiss }: { toast: ToastEntry; onDismiss: () => void }) {
  const duration = toast.duration ?? (toast.tone === 'error' ? 8000 : 4000);
  const [paused, setPaused] = useState(false);
  const remaining = useRef(duration);
  const dismissRef = useRef(onDismiss);
  dismissRef.current = onDismiss;

  useEffect(() => {
    if (paused || !Number.isFinite(remaining.current)) return;
    const started = Date.now();
    const timer = window.setTimeout(() => dismissRef.current(), remaining.current);
    return () => {
      window.clearTimeout(timer);
      remaining.current = Math.max(1000, remaining.current - (Date.now() - started));
    };
  }, [paused]);

  const Icon = toast.tone === 'success' ? CircleCheck : toast.tone === 'error' ? CircleAlert : Info;

  return (
    <div
      role={toast.tone === 'error' ? 'alert' : 'status'}
      aria-live={toast.tone === 'error' ? 'assertive' : 'polite'}
      onMouseEnter={() => setPaused(true)}
      onMouseLeave={() => setPaused(false)}
      onFocus={() => setPaused(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setPaused(false);
      }}
      className={cn(
        'pointer-events-auto flex items-start gap-2.5 rounded-md border bg-surface-raised px-3 py-2.5 text-ui shadow-overlay',
        toast.tone === 'error' ? 'border-danger/60' : 'border-line',
      )}
    >
      <Icon
        aria-hidden="true"
        className={cn(
          'mt-px size-4 shrink-0',
          toast.tone === 'success' && 'text-success',
          toast.tone === 'error' && 'text-danger',
          toast.tone === 'info' && 'text-primary',
        )}
      />
      <div className="min-w-0 flex-1">
        <p className={cn('break-words', toast.description && 'font-semibold')}>{toast.title}</p>
        {toast.description && <p className="mt-0.5 text-xs break-words text-muted">{toast.description}</p>}
        {toast.action && (
          <button
            type="button"
            onClick={() => {
              toast.action?.onClick();
              onDismiss();
            }}
            className="mt-1.5 cursor-pointer text-xs font-semibold text-primary hover:underline"
          >
            {toast.action.label}
          </button>
        )}
      </div>
      <button
        type="button"
        aria-label="Hinweis schließen"
        onClick={onDismiss}
        className="-m-1 grid size-6 shrink-0 cursor-pointer place-items-center rounded-sm text-muted hover:bg-surface hover:text-text"
      >
        <X className="size-3.5" />
      </button>
    </div>
  );
}

export function useToast(): ToastApi {
  const ctx = useContext(ToastContext);
  if (!ctx) throw new Error('useToast outside ToastProvider');
  return ctx;
}

/** Like `useToast`, but returns null outside a provider (for shared components that toast only when they can). */
export function useOptionalToast(): ToastApi | null {
  return useContext(ToastContext);
}
