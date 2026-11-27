import { Badge, type BadgeTone } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Dialog } from '@fanout/ui/components/dialog';
import { PlatformDot } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { CircleAlert, Info, Loader2, Search, TriangleAlert, X } from 'lucide-react';
import type { ComponentProps, ReactNode } from 'react';
import { type ChannelRef, errorMessage } from '../api';
import { initials } from '../format';

export function Avatar({ name, className }: { name: string; className?: string }) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        'grid size-[26px] shrink-0 place-items-center rounded-full border border-line bg-surface-raised text-[11px] font-semibold',
        className,
      )}
    >
      {initials(name)}
    </span>
  );
}

export function PageHeader({
  title,
  count,
  description,
  actions,
}: {
  title: string;
  count?: number;
  description?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-start justify-between gap-3">
      <div className="flex min-w-0 flex-col gap-1">
        <div className="flex items-center gap-2.5">
          <h1 className="text-xl font-semibold">{title}</h1>
          {count !== undefined && <span className="text-muted">{count}</span>}
        </div>
        {description && <p className="max-w-3xl text-muted">{description}</p>}
      </div>
      {actions && <div className="flex items-center gap-2">{actions}</div>}
    </div>
  );
}

export function LoadingState({ label = 'Wird geladen…', className }: { label?: string; className?: string }) {
  return (
    <div role="status" className={cn('flex items-center justify-center gap-2 px-4 py-10 text-muted', className)}>
      <Loader2 aria-hidden="true" className="size-4 animate-spin" />
      <span>{label}</span>
    </div>
  );
}

export function ErrorState({ error, onRetry, className }: { error: unknown; onRetry?: () => void; className?: string }) {
  return (
    <div role="alert" className={cn('flex flex-col items-center gap-3 px-6 py-10 text-center', className)}>
      <CircleAlert aria-hidden="true" className="size-7 text-danger" />
      <div className="flex flex-col gap-1">
        <p className="text-[15px] font-semibold">Laden fehlgeschlagen</p>
        <p className="max-w-md text-xs text-muted">{errorMessage(error)}</p>
      </div>
      {onRetry && (
        <Button size="sm" onClick={onRetry}>
          Erneut versuchen
        </Button>
      )}
    </div>
  );
}

/** Inline error under a form or action. Renders nothing without an error. */
export function InlineError({ error, className }: { error: unknown; className?: string }) {
  if (!error) return null;
  return (
    <p role="alert" className={cn('flex items-start gap-1.5 text-xs text-danger', className)}>
      <CircleAlert aria-hidden="true" className="mt-px size-3.5 shrink-0" />
      <span>{typeof error === 'string' ? error : errorMessage(error)}</span>
    </p>
  );
}

const NOTICE_TONE = {
  info: { icon: Info, className: 'text-muted', iconClass: 'text-primary' },
  success: { icon: Info, className: 'border-success/50', iconClass: 'text-success' },
  warning: { icon: TriangleAlert, className: 'border-warning/50', iconClass: 'text-warning' },
  danger: { icon: CircleAlert, className: 'border-danger/50', iconClass: 'text-danger' },
} as const;

/** The workbench "note": a sunken, bordered hint box. */
export function Notice({
  tone = 'info',
  children,
  onDismiss,
  className,
  role,
}: {
  tone?: keyof typeof NOTICE_TONE;
  children: ReactNode;
  onDismiss?: () => void;
  className?: string;
  role?: 'status' | 'alert';
}) {
  const t = NOTICE_TONE[tone];
  const Icon = t.icon;
  return (
    <div
      role={role}
      className={cn('flex items-start gap-2.5 rounded-[5px] border border-line bg-surface-sunken px-3 py-2.5 text-[12.5px]', t.className, className)}
    >
      <Icon aria-hidden="true" className={cn('mt-px size-4 shrink-0', t.iconClass)} />
      <div className="min-w-0 flex-1">{children}</div>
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

const chipBase =
  'inline-flex h-6 items-center gap-1.5 whitespace-nowrap rounded-full border border-line bg-transparent px-[9px] text-xs text-text';

/** A static pill. */
export function Chip({ className, ...props }: ComponentProps<'span'>) {
  return <span className={cn(chipBase, className)} {...props} />;
}

/** A pill that toggles; announced as a pressed/unpressed button. */
export function ToggleChip({ pressed, className, children, ...props }: Omit<ComponentProps<'button'>, 'type'> & { pressed: boolean }) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      className={cn(
        chipBase,
        'cursor-pointer hover:border-line-strong disabled:cursor-default disabled:opacity-50',
        pressed && 'border-primary bg-accent-soft text-primary hover:border-primary',
        className,
      )}
      {...props}
    >
      {children}
    </button>
  );
}

export function SearchInput({
  value,
  onChange,
  placeholder,
  label,
  className,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
  label: string;
  className?: string;
}) {
  return (
    <div
      className={cn(
        'flex h-7 w-full max-w-[320px] items-center gap-2 rounded-sm border border-line bg-surface-sunken px-2 text-muted has-focus-visible:outline-2 has-focus-visible:outline-primary',
        className,
      )}
    >
      <Search aria-hidden="true" className="size-3.5 shrink-0" />
      <input
        type="search"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        aria-label={label}
        className="h-full min-w-0 flex-1 bg-transparent text-[12.5px] text-text outline-none placeholder:text-muted"
      />
    </div>
  );
}

export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  children,
  confirmLabel,
  pending,
  error,
  onConfirm,
  danger = true,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  children: ReactNode;
  confirmLabel: string;
  pending?: boolean;
  error?: unknown;
  onConfirm: () => void;
  danger?: boolean;
}) {
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={title}
      footer={
        <>
          <Button onClick={() => onOpenChange(false)}>Abbrechen</Button>
          <Button
            variant={danger ? 'default' : 'primary'}
            className={danger ? 'border-danger/60 text-danger hover:border-danger' : undefined}
            disabled={pending}
            onClick={onConfirm}
          >
            {pending && <Loader2 aria-hidden="true" className="animate-spin" />}
            {confirmLabel}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3 text-[13px]">
        {children}
        <InlineError error={error} />
      </div>
    </Dialog>
  );
}

const ROLE_TONE: Record<string, BadgeTone> = {
  admin: 'danger',
  publisher: 'accent',
  editor: 'success',
  analyst: 'warning',
  viewer: 'muted',
};

export function roleTone(key: string): BadgeTone {
  return ROLE_TONE[key] ?? 'accent';
}

export function RoleBadge({ role, className }: { role: { key: string; name: string }; className?: string }) {
  return (
    <Badge tone={roleTone(role.key)} className={className}>
      {role.name}
    </Badge>
  );
}

/** Channel with its platform dot, or "Alle Kanäle" for unscoped assignments. */
export function ScopeLabel({ channel, className }: { channel: ChannelRef | null; className?: string }) {
  if (!channel) return <span className={className}>Alle Kanäle</span>;
  return <PlatformDot platform={channel.platform} label={channel.display_name} className={className} />;
}

/** Visually hidden text for screen readers. */
export function SrOnly({ children }: { children: ReactNode }) {
  return <span className="sr-only">{children}</span>;
}

export function Spinner({ className }: { className?: string }) {
  return <Loader2 aria-hidden="true" className={cn('size-4 animate-spin', className)} />;
}
