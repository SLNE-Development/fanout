import { Dialog as BaseDialog } from '@base-ui/react/dialog';
import { cn } from '@fanout/ui/cn';
import { X } from 'lucide-react';
import type { ReactNode } from 'react';

/** A bottom sheet (modal), sized for thumbs: full width, above the home indicator. */
export function Sheet({
  open,
  onOpenChange,
  title,
  children,
  footer,
  className,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  children: ReactNode;
  footer?: ReactNode;
  className?: string;
}) {
  return (
    <BaseDialog.Root open={open} onOpenChange={(next) => onOpenChange(next)}>
      <BaseDialog.Portal>
        <BaseDialog.Backdrop className="fixed inset-0 z-40 bg-scrim" />
        <BaseDialog.Popup
          className={cn(
            'fixed inset-x-0 bottom-0 z-50 flex max-h-[85dvh] flex-col rounded-t-xl border-t border-line bg-surface text-text shadow-overlay pb-safe',
            className,
          )}
        >
          <div className="mx-auto mt-2 h-1 w-10 rounded-full bg-line" aria-hidden="true" />
          <div className="flex items-center gap-2 px-4 pt-2 pb-1">
            <BaseDialog.Title className="text-base font-semibold">{title}</BaseDialog.Title>
            <BaseDialog.Close aria-label="Schließen" className="ml-auto grid size-10 cursor-pointer place-items-center rounded-md hover:bg-surface-raised">
              <X className="size-5" />
            </BaseDialog.Close>
          </div>
          <div className="min-h-0 flex-1 overflow-auto px-4 py-2">{children}</div>
          {footer && <div className="flex gap-2 px-4 pt-2 pb-3">{footer}</div>}
        </BaseDialog.Popup>
      </BaseDialog.Portal>
    </BaseDialog.Root>
  );
}
