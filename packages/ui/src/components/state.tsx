/**
 * Loading, error and empty states with one wording across the apps:
 * "Wird geladen…", "Laden fehlgeschlagen" + "Erneut versuchen".
 */
import { CircleAlert, LoaderCircle, RefreshCw } from 'lucide-react';
import type { ComponentProps, ReactNode } from 'react';
import { cn } from '../cn';
import { formatError } from '../errors';
import { Button } from './button';

export const LOADING_LABEL = 'Wird geladen…';

/** A spinning indicator. With `label` it is announced as a status, without it is decorative. */
export function Spinner({ className, label }: { className?: string; label?: string }) {
  return label ? (
    <LoaderCircle role="status" aria-label={label} className={cn('size-4 shrink-0 animate-spin', className)} />
  ) : (
    <LoaderCircle aria-hidden="true" className={cn('size-4 shrink-0 animate-spin', className)} />
  );
}

export function LoadingState({ label = LOADING_LABEL, className }: { label?: string; className?: string }) {
  return (
    <div role="status" className={cn('flex items-center justify-center gap-2 px-4 py-10 text-xs text-muted', className)}>
      <Spinner />
      <span>{label}</span>
    </div>
  );
}

export function ErrorState({
  error,
  onRetry,
  title = 'Laden fehlgeschlagen',
  className,
}: {
  error: unknown;
  onRetry?: () => void;
  title?: string;
  className?: string;
}) {
  return (
    <div role="alert" className={cn('flex flex-col items-center gap-3 px-6 py-10 text-center', className)}>
      <CircleAlert aria-hidden="true" className="size-7 text-danger" />
      <div className="flex flex-col gap-1">
        <p className="text-title font-semibold">{title}</p>
        {error !== undefined && error !== null && <p className="max-w-md text-xs text-muted">{formatError(error)}</p>}
      </div>
      {onRetry && (
        <Button size="sm" onClick={onRetry}>
          <RefreshCw aria-hidden="true" />
          Erneut versuchen
        </Button>
      )}
    </div>
  );
}

/** Empty state with an icon, a title and an optional action. */
export function EmptyState({
  icon,
  title,
  description,
  action,
  className,
}: {
  icon: ReactNode;
  title: string;
  description?: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn('flex flex-col items-center gap-2 px-6 py-12 text-center', className)}>
      <div className="text-muted [&_svg]:size-8">{icon}</div>
      <p className="text-title font-semibold">{title}</p>
      {description && <p className="max-w-sm text-xs text-muted">{description}</p>}
      {action && <div className="mt-2">{action}</div>}
    </div>
  );
}

/** Inline error under a form or action. Renders nothing without an error. */
export function InlineError({ error, className }: { error: unknown; className?: string }) {
  if (error === null || error === undefined || error === false || error === '') return null;
  return (
    <p role="alert" className={cn('flex items-start gap-1.5 text-xs text-danger', className)}>
      <CircleAlert aria-hidden="true" className="mt-px size-3.5 shrink-0" />
      <span>{formatError(error)}</span>
    </p>
  );
}

/** A pulsing placeholder block while content loads. */
export function Skeleton({ className, ...props }: ComponentProps<'div'>) {
  return <div aria-hidden="true" className={cn('animate-pulse rounded-sm bg-surface-raised', className)} {...props} />;
}
