import { Dialog as BaseDialog } from '@base-ui/react/dialog';
import { X } from 'lucide-react';
import { type ReactNode, type RefObject, useRef } from 'react';
import { cn } from '../cn';

/** Elements that get the focus when a dialog opens: an explicit `data-autofocus`, otherwise the first form field. */
const FIRST_FIELD =
  '[data-autofocus], input:not([type=hidden]):not([disabled]):not([readonly]), textarea:not([disabled]):not([readonly]), select:not([disabled])';

/**
 * A centred modal dialog. Pass `side` to dock it as a sheet on the right edge instead.
 *
 * Focus goes to `initialFocus` if given, else to the first `[data-autofocus]` element or form field in the body, else
 * to the first button in the footer – never to the close button in the header.
 */
export function Dialog({
  open,
  onOpenChange,
  title,
  description,
  side = false,
  className,
  children,
  footer,
  initialFocus,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: ReactNode;
  side?: boolean;
  className?: string;
  children: ReactNode;
  footer?: ReactNode;
  initialFocus?: RefObject<HTMLElement | null>;
}) {
  const bodyRef = useRef<HTMLDivElement>(null);
  const footerRef = useRef<HTMLDivElement>(null);

  function pickFocus(): HTMLElement | boolean {
    if (initialFocus?.current) return initialFocus.current;
    const field = bodyRef.current?.querySelector<HTMLElement>(FIRST_FIELD) ?? footerRef.current?.querySelector<HTMLElement>('[data-autofocus]');
    if (field) return field;
    const button = footerRef.current?.querySelector<HTMLElement>('button:not([disabled])');
    return button ?? true;
  }

  return (
    <BaseDialog.Root open={open} onOpenChange={(next) => onOpenChange(next)}>
      <BaseDialog.Portal>
        <BaseDialog.Backdrop className="fixed inset-0 z-40 bg-scrim" />
        <BaseDialog.Popup
          initialFocus={pickFocus}
          className={cn(
            'fixed z-50 flex flex-col bg-surface text-text shadow-overlay',
            side
              ? 'top-0 right-0 h-full w-[400px] max-w-full border-l border-line'
              : 'top-1/2 left-1/2 max-h-[85vh] w-[480px] max-w-[calc(100vw-32px)] -translate-x-1/2 -translate-y-1/2 rounded-lg',
            className,
          )}
        >
          <div className="flex items-center gap-2 border-b border-line px-4 py-3">
            <BaseDialog.Title className="text-title font-semibold">{title}</BaseDialog.Title>
            <BaseDialog.Close
              aria-label="Schließen"
              className="ml-auto grid size-7 cursor-pointer place-items-center rounded-sm hover:bg-surface-raised"
            >
              <X className="size-4" />
            </BaseDialog.Close>
          </div>
          {description && <BaseDialog.Description className="px-4 pt-3 text-xs text-muted">{description}</BaseDialog.Description>}
          <div ref={bodyRef} className="min-h-0 flex-1 overflow-auto p-4">
            {children}
          </div>
          {footer && (
            <div ref={footerRef} className="flex justify-end gap-2 border-t border-line px-4 py-3">
              {footer}
            </div>
          )}
        </BaseDialog.Popup>
      </BaseDialog.Portal>
    </BaseDialog.Root>
  );
}
