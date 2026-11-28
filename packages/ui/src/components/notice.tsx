import { CircleAlert, CircleCheck, Info, TriangleAlert, X } from 'lucide-react';
import type { ReactNode } from 'react';
import { cn } from '../cn';

export type NoticeTone = 'info' | 'success' | 'warning' | 'danger';

const TONE: Record<NoticeTone, { icon: typeof Info; box: string; icon_: string }> = {
  info: { icon: Info, box: 'border-line', icon_: 'text-primary' },
  success: { icon: CircleCheck, box: 'border-success/50', icon_: 'text-success' },
  warning: { icon: TriangleAlert, box: 'border-warning/50', icon_: 'text-warning' },
  danger: { icon: CircleAlert, box: 'border-danger/50', icon_: 'text-danger' },
};

/** The workbench "note": a sunken, bordered hint box with an optional title and close button. */
export function Notice({
  tone = 'info',
  title,
  children,
  action,
  onDismiss,
  className,
  role,
}: {
  tone?: NoticeTone;
  title?: ReactNode;
  children?: ReactNode;
  action?: ReactNode;
  onDismiss?: () => void;
  className?: string;
  role?: 'status' | 'alert';
}) {
  const t = TONE[tone];
  const Icon = t.icon;
  return (
    <div
      role={role}
      className={cn(
        'flex items-start gap-2.5 rounded-[5px] border bg-surface-sunken px-3 py-2.5 text-ui [&_b]:font-semibold',
        t.box,
        className,
      )}
    >
      <Icon aria-hidden="true" className={cn('mt-px size-4 shrink-0', t.icon_)} />
      <div className="min-w-0 flex-1">
        {title && <p className="font-semibold">{title}</p>}
        {children && <div className={cn(title && 'mt-0.5 text-muted')}>{children}</div>}
      </div>
      {action && <div className="shrink-0">{action}</div>}
      {onDismiss && (
        <button
          type="button"
          aria-label="Hinweis schließen"
          onClick={onDismiss}
          className="-m-1 grid size-6 shrink-0 cursor-pointer place-items-center rounded-sm text-muted hover:bg-surface-raised hover:text-text"
        >
          <X className="size-3.5" />
        </button>
      )}
    </div>
  );
}
