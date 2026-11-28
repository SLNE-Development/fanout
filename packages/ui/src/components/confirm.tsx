import { createContext, type ReactNode, useCallback, useContext, useRef, useState } from 'react';
import { Button } from './button';
import { Dialog } from './dialog';
import { InlineError, Spinner } from './state';

/**
 * A confirmation dialog. The confirm button gets the focus – for `danger` dialogs the cancel button does, so Enter never
 * destroys anything by accident; while `pending` the dialog cannot be closed and the
 * button shows a spinner; `error` is shown above the buttons and keeps the dialog open.
 */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  children,
  confirmLabel = 'OK',
  cancelLabel = 'Abbrechen',
  danger = false,
  pending = false,
  error,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: ReactNode;
  children?: ReactNode;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
  pending?: boolean;
  error?: unknown;
  onConfirm: () => void;
}) {
  const close = (next: boolean) => {
    if (!next && pending) return;
    onOpenChange(next);
  };
  return (
    <Dialog
      open={open}
      onOpenChange={close}
      title={title}
      footer={
        <>
          <Button data-autofocus={danger || undefined} onClick={() => close(false)} disabled={pending}>
            {cancelLabel}
          </Button>
          <Button data-autofocus={!danger || undefined} variant={danger ? 'danger-solid' : 'primary'} disabled={pending} onClick={onConfirm}>
            {pending && <Spinner />}
            {confirmLabel}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3 text-sm">
        {description && <div className="text-muted [&_b]:font-semibold [&_b]:text-text">{description}</div>}
        {children}
        <InlineError error={error} />
      </div>
    </Dialog>
  );
}

export type ConfirmOptions = {
  title: string;
  description?: ReactNode;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
  /**
   * Runs when the user confirms. While its promise is pending the dialog shows a spinner; if it throws, the error is
   * shown in the dialog and the user can retry or cancel. `confirm()` resolves true only after it succeeded.
   */
  onConfirm?: () => unknown;
};

export type ConfirmFn = (options: ConfirmOptions) => Promise<boolean>;

const ConfirmContext = createContext<ConfirmFn | null>(null);

/** Promise-based confirmation: `if (await confirm({ title, danger: true, onConfirm: () => api.delete(id) })) …`. */
export function ConfirmProvider({ children }: { children: ReactNode }) {
  const [options, setOptions] = useState<ConfirmOptions | null>(null);
  const [open, setOpen] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const resolver = useRef<((value: boolean) => void) | null>(null);

  const confirm = useCallback<ConfirmFn>((opts) => {
    resolver.current?.(false);
    setOptions(opts);
    setError(null);
    setPending(false);
    setOpen(true);
    return new Promise<boolean>((resolve) => {
      resolver.current = resolve;
    });
  }, []);

  const finish = (value: boolean) => {
    resolver.current?.(value);
    resolver.current = null;
    setOpen(false);
  };

  async function accept() {
    if (!options?.onConfirm) return finish(true);
    setPending(true);
    setError(null);
    try {
      await options.onConfirm();
      setPending(false);
      finish(true);
    } catch (e) {
      setPending(false);
      setError(e);
    }
  }

  return (
    <ConfirmContext.Provider value={confirm}>
      {children}
      <ConfirmDialog
        open={open}
        onOpenChange={(next) => !next && finish(false)}
        title={options?.title ?? ''}
        description={options?.description}
        confirmLabel={options?.confirmLabel}
        cancelLabel={options?.cancelLabel}
        danger={options?.danger}
        pending={pending}
        error={error}
        onConfirm={() => void accept()}
      />
    </ConfirmContext.Provider>
  );
}

export function useConfirm(): ConfirmFn {
  const ctx = useContext(ConfirmContext);
  if (!ctx) throw new Error('useConfirm outside ConfirmProvider');
  return ctx;
}
