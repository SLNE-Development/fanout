/** Admin-specific building blocks. Generic ones (states, chips, notices, confirm, toast, menu) come from @fanout/ui. */
import { Badge, type BadgeTone } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { PlatformDot } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { cn } from '@fanout/ui/cn';
import { formatError } from '@fanout/ui/errors';
import { RefreshCw, Search } from 'lucide-react';
import type { ReactNode } from 'react';
import type { ChannelRef } from '../api';
import { initials } from '../format';
import { permLabel } from '../labels';

export function Avatar({ name, className }: { name: string; className?: string }) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        'grid size-[26px] shrink-0 place-items-center rounded-full border border-line bg-surface-raised text-micro font-semibold',
        className,
      )}
    >
      {initials(name)}
    </span>
  );
}

/** Page title row. The title equals the navigation label; the create action is the primary button on the right. */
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
        className="h-full min-w-0 flex-1 bg-transparent text-ui text-text outline-none placeholder:text-muted"
      />
    </div>
  );
}

/**
 * A secondary query failed (e.g. the channel list next to a group). Says so instead of rendering the missing data
 * as "empty".
 */
export function QueryError({ what, error, onRetry, className }: { what: string; error: unknown; onRetry?: () => void; className?: string }) {
  return (
    <Notice
      tone="danger"
      role="alert"
      className={className}
      title={`${what} konnten nicht geladen werden.`}
      action={
        onRetry && (
          <Button size="sm" onClick={onRetry}>
            <RefreshCw aria-hidden="true" />
            Erneut versuchen
          </Button>
        )
      }
    >
      {formatError(error)}
    </Notice>
  );
}

/** A permission in plain words, with its key as tooltip. */
export function PermissionName({ permission }: { permission: string }) {
  return (
    <b className="font-semibold text-text" title={permission}>
      „{permLabel(permission)}“
    </b>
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
