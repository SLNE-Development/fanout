import { Dialog as BaseDialog } from '@base-ui/react/dialog';
import { X } from 'lucide-react';
import type { ReactNode } from 'react';
import { cn } from '../cn';

/** A centred modal dialog. Pass `side` to dock it as a sheet on the right edge instead. */
export function Dialog({
  open,
  onOpenChange,
  title,
  description,
  side = false,
  className,
  children,
  footer,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description?: string;
  side?: boolean;
  className?: string;
  children: ReactNode;
  footer?: ReactNode;
}) {
  return (
    <BaseDialog.Root open={open} onOpenChange={(next) => onOpenChange(next)}>
      <BaseDialog.Portal>
        <BaseDialog.Backdrop className="fixed inset-0 z-40 bg-scrim" />
        <BaseDialog.Popup
          className={cn(
            'fixed z-50 flex flex-col bg-surface text-text shadow-overlay',
            side
              ? 'top-0 right-0 h-full w-[400px] max-w-full border-l border-line'
              : 'top-1/2 left-1/2 max-h-[85vh] w-[480px] max-w-[calc(100vw-32px)] -translate-x-1/2 -translate-y-1/2 rounded-lg',
            className,
          )}
        >
          <div className="flex items-center gap-2 border-b border-line px-4 py-3">
            <BaseDialog.Title className="text-[15px] font-semibold">{title}</BaseDialog.Title>
            <BaseDialog.Close
              aria-label="Schließen"
              className="ml-auto grid size-7 cursor-pointer place-items-center rounded-sm hover:bg-surface-raised"
            >
              <X className="size-4" />
            </BaseDialog.Close>
          </div>
          {description && <BaseDialog.Description className="px-4 pt-3 text-xs text-muted">{description}</BaseDialog.Description>}
          <div className="min-h-0 flex-1 overflow-auto p-4">{children}</div>
          {footer && <div className="flex justify-end gap-2 border-t border-line px-4 py-3">{footer}</div>}
        </BaseDialog.Popup>
      </BaseDialog.Portal>
    </BaseDialog.Root>
  );
}
