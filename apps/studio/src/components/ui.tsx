/** Small building blocks on top of @fanout/ui that the workbench screens share. */
import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { PLATFORM_LABEL } from '@fanout/ui/components/misc';
import { Switch } from '@fanout/ui/components/switch';
import { cn } from '@fanout/ui/cn';
import { CircleAlert, Info, LoaderCircle, RefreshCw, Search, TriangleAlert } from 'lucide-react';
import { useId, type ComponentProps, type ReactNode } from 'react';
import { POST_STATUS } from '../lib/constants';
import { errorMessage, type ChannelRef, type Platform, type PostStatus } from '../lib/hub';

/** A pill-shaped toggle (filter chips, hashtag sets). */
export function Chip({ active = false, className, ...props }: ComponentProps<'button'> & { active?: boolean }) {
  return (
    <button
      type="button"
      aria-pressed={active}
      className={cn(
        'inline-flex h-6 cursor-pointer items-center gap-1.5 rounded-full border border-line bg-transparent px-2.5 text-xs whitespace-nowrap text-text hover:border-line-strong disabled:cursor-default disabled:opacity-50 [&_svg]:size-3.5',
        active && 'border-primary bg-accent-soft text-primary hover:border-primary',
        className,
      )}
      {...props}
    />
  );
}

/** Static chip without interaction (tags in read-only places). */
export function ChipTag({ className, ...props }: ComponentProps<'span'>) {
  return (
    <span
      className={cn('inline-flex h-6 items-center gap-1.5 rounded-full border border-line px-2.5 text-xs whitespace-nowrap [&_svg]:size-3.5', className)}
      {...props}
    />
  );
}

export function StatusBadge({ status, children, className }: { status: PostStatus; children?: ReactNode; className?: string }) {
  const s = POST_STATUS[status];
  return (
    <Badge tone={s.tone} className={className}>
      <span aria-hidden="true" className="size-[7px] rounded-full bg-current" />
      {children ?? s.label}
    </Badge>
  );
}

const ICON_TONE: Record<Platform, string> = { youtube: 'text-yt', tiktok: 'text-tt', instagram: 'text-ig' };

/** Small platform glyph in the platform colour, so channels with similar names stay distinguishable. */
export function PlatformIcon({ platform, className, label = false }: { platform: Platform; className?: string; label?: boolean }) {
  const svg = {
    width: 14,
    height: 14,
    viewBox: '0 0 16 16',
    className: cn('shrink-0', ICON_TONE[platform], className),
    'aria-hidden': label ? undefined : true,
    role: label ? 'img' : undefined,
    'aria-label': label ? PLATFORM_LABEL[platform] : undefined,
  } as const;
  if (platform === 'youtube')
    return (
      <svg {...svg}>
        <rect x="0.5" y="2.5" width="15" height="11" rx="3.2" fill="currentColor" />
        <path d="M6.4 5.4v5.2L10.8 8z" fill="var(--surface)" />
      </svg>
    );
  if (platform === 'tiktok')
    return (
      <svg {...svg}>
        <path d="M8.6 1h2.3c.2 1.7 1.3 2.9 3.1 3.1v2.3a5.2 5.2 0 0 1-3.1-1v5.1a4 4 0 1 1-4-4v2.3a1.7 1.7 0 1 0 1.7 1.7z" fill="currentColor" />
      </svg>
    );
  return (
    <svg {...svg}>
      <rect x="1.5" y="1.5" width="13" height="13" rx="3.8" fill="none" stroke="currentColor" strokeWidth="1.6" />
      <circle cx="8" cy="8" r="3" fill="none" stroke="currentColor" strokeWidth="1.6" />
      <circle cx="11.9" cy="4.1" r="0.95" fill="currentColor" />
    </svg>
  );
}

/** Platform glyph plus channel name; the platform is spelled out for screen readers and in the tooltip. */
export function ChannelLabel({
  channel,
  className,
  bold,
}: {
  channel: Pick<ChannelRef, 'platform' | 'display_name'>;
  className?: string;
  bold?: boolean;
}) {
  return (
    <span className={cn('inline-flex min-w-0 items-center gap-1.5 text-xs', bold && 'font-semibold', className)} title={`${PLATFORM_LABEL[channel.platform]} · ${channel.display_name}`}>
      <PlatformIcon platform={channel.platform} />
      <span className="sr-only">{PLATFORM_LABEL[channel.platform]}:</span>
      <span className="min-w-0 truncate">{channel.display_name}</span>
    </span>
  );
}

/** Platform glyph plus platform name (for places about the platform rather than one channel). */
export function PlatformLabel({ platform, className, iconOnly }: { platform: Platform; className?: string; iconOnly?: boolean }) {
  return (
    <span className={cn('inline-flex items-center gap-1.5 whitespace-nowrap', className)} title={iconOnly ? PLATFORM_LABEL[platform] : undefined}>
      <PlatformIcon platform={platform} label={iconOnly} />
      {!iconOnly && <span>{PLATFORM_LABEL[platform]}</span>}
    </span>
  );
}

/** The search box used in sidebars (Library, Assets). */
export function SearchField({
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
    <label
      className={cn(
        'flex h-7 items-center gap-2 rounded-sm border border-line bg-surface-sunken px-2 text-muted focus-within:outline-2 focus-within:outline-primary',
        className,
      )}
    >
      <Search aria-hidden="true" className="size-3.5" />
      <input
        type="search"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        aria-label={label}
        className="min-w-0 flex-1 border-0 bg-transparent text-[12.5px] text-text outline-none placeholder:text-muted"
      />
    </label>
  );
}

/** Dims content while it still shows the previous result and fresh data is on its way. */
export function Refreshing({ active, className, children }: { active: boolean; className?: string; children: ReactNode }) {
  return (
    <div aria-busy={active || undefined} className={cn('transition-opacity duration-150', active && 'opacity-55', className)}>
      {children}
    </div>
  );
}

export function Spinner({ className, label = 'Lädt…' }: { className?: string; label?: string }) {
  return <LoaderCircle role="status" aria-label={label} className={cn('size-4 animate-spin text-muted', className)} />;
}

export function LoadingState({ label = 'Lädt…', className }: { label?: string; className?: string }) {
  return (
    <div className={cn('flex items-center justify-center gap-2 py-12 text-xs text-muted', className)}>
      <LoaderCircle aria-hidden="true" className="size-4 animate-spin" />
      <span role="status">{label}</span>
    </div>
  );
}

export function ErrorState({ error, onRetry, title = 'Konnte nicht geladen werden', className }: { error: unknown; onRetry?: () => void; title?: string; className?: string }) {
  return (
    <div role="alert" className={cn('flex flex-col items-center gap-2 px-6 py-10 text-center', className)}>
      <CircleAlert aria-hidden="true" className="size-7 text-danger" />
      <p className="text-[14px] font-semibold">{title}</p>
      <p className="max-w-md text-xs text-muted">{errorMessage(error)}</p>
      {onRetry && (
        <Button className="mt-1" onClick={onRetry}>
          <RefreshCw />
          Erneut versuchen
        </Button>
      )}
    </div>
  );
}

/** Inline notice box (`.note` in the mockups). */
export function Note({ tone = 'info', className, children }: { tone?: 'info' | 'warning' | 'danger'; className?: string; children: ReactNode }) {
  const Icon = tone === 'info' ? Info : tone === 'warning' ? TriangleAlert : CircleAlert;
  return (
    <div
      className={cn(
        'flex items-start gap-2.5 rounded-[5px] border border-line bg-surface-sunken px-3 py-2.5 text-[12.5px] text-muted [&_b]:font-semibold [&_b]:text-text',
        tone === 'warning' && 'border-warning',
        tone === 'danger' && 'border-danger',
      )}
    >
      <Icon aria-hidden="true" className={cn('mt-px size-4 shrink-0', tone === 'warning' && 'text-warning', tone === 'danger' && 'text-danger')} />
      <div className={cn('min-w-0', className)}>{children}</div>
    </div>
  );
}

/** Switch with a visible label (`.sw` rows in the composer). `hint` is the technical field name, shown only as a tooltip. */
export function SwitchField({
  label,
  hint,
  help,
  checked,
  onChange,
  disabled,
  className,
}: {
  label: ReactNode;
  hint?: string;
  help?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  className?: string;
}) {
  const id = useId();
  return (
    <div className={cn('flex min-w-0 items-center gap-2.5 text-[13px]', className)}>
      <label className={cn('flex min-w-min flex-1 cursor-pointer items-center gap-2.5', disabled && 'cursor-default')} title={hint}>
        <Switch checked={checked} onCheckedChange={(v) => onChange(v)} disabled={disabled} aria-describedby={help ? `${id}-help` : undefined} />
        <span className={cn(disabled && 'opacity-60')}>{label}</span>
      </label>
      {help && (
        <span id={`${id}-help`} className="text-xs text-muted">
          {help}
        </span>
      )}
    </div>
  );
}

/** Key/value grid (`.kv`). */
export function KeyValue({ items, labelWidth = 120, className }: { items: [ReactNode, ReactNode][]; labelWidth?: number; className?: string }) {
  return (
    <dl className={cn('grid gap-x-3 gap-y-2 text-[12.5px]', className)} style={{ gridTemplateColumns: `${labelWidth}px minmax(0, 1fr)` }}>
      {items.map(([k, v], i) => (
        <div key={i} className="contents">
          <dt className="text-muted">{k}</dt>
          <dd className="m-0 min-w-0">{v}</dd>
        </div>
      ))}
    </dl>
  );
}

/**
 * Label row with an optional plain-language note ("nur YouTube") and a right-aligned counter (`.field-h`).
 * `hint` is the technical field name and only appears as a tooltip.
 */
export function FieldHead({
  label,
  htmlFor,
  hint,
  note,
  counter,
  over,
}: {
  label: string;
  htmlFor?: string;
  hint?: string;
  note?: string;
  counter?: string;
  over?: boolean;
}) {
  return (
    <div className="flex min-w-0 items-baseline gap-2">
      <label htmlFor={htmlFor} className="text-[12.5px] font-semibold whitespace-nowrap" title={hint}>
        {label}
      </label>
      {note && <span className="truncate text-[11px] text-muted">{note}</span>}
      {counter && <span className={cn('ml-auto font-mono text-xs whitespace-nowrap text-muted', over && 'font-semibold text-danger')}>{counter}</span>}
    </div>
  );
}

/** Tinted placeholder or image tile (`.thumb`), with an optional duration label. */
export function Thumb({ src, tint, className, label, children, alt = '' }: { src?: string | null; tint: string; className?: string; label?: string; children?: ReactNode; alt?: string }) {
  return (
    <div className={cn('relative grid place-items-center overflow-hidden rounded-sm text-muted', className)} style={{ background: tint }}>
      {src ? <img src={src} alt={alt} className="absolute inset-0 size-full object-cover" draggable={false} /> : children}
      {label && <span className="absolute right-1.5 bottom-1.5 rounded-[3px] bg-black/70 px-1.5 py-px font-mono text-[10.5px] text-white">{label}</span>}
    </div>
  );
}

/** Section header inside side panels (`.panel-h`). */
export function PanelHeader({ title, actions, className }: { title: ReactNode; actions?: ReactNode; className?: string }) {
  return (
    <div className={cn('flex items-center justify-between gap-2 px-3 pt-3 pb-2 font-semibold', className)}>
      <span className="min-w-0 truncate">{title}</span>
      {actions && <div className="flex items-center gap-0.5">{actions}</div>}
    </div>
  );
}

/** Row in a sidebar tree or nav list (`.tree-r` / `.nav-i`). */
export function NavRow({ active, count, className, children, ...props }: ComponentProps<'button'> & { active?: boolean; count?: ReactNode }) {
  return (
    <button
      type="button"
      aria-current={active ? 'true' : undefined}
      className={cn(
        'flex h-7.5 w-full min-w-0 cursor-pointer items-center gap-2 rounded-sm px-2.5 text-left text-[13px] text-muted hover:bg-surface-raised hover:text-text [&_svg]:size-4 [&_svg]:shrink-0',
        active && 'bg-surface-raised font-semibold text-text shadow-[inset_2px_0_0_var(--accent)]',
        className,
      )}
      {...props}
    >
      <span className="flex min-w-0 flex-1 items-center gap-2 truncate">{children}</span>
      {count !== undefined && <span className="ml-auto font-mono text-[11.5px] font-normal text-muted">{count}</span>}
    </button>
  );
}

export function KpiCard({ label, value, delta, title, className }: { label: string; value: ReactNode; delta?: ReactNode; title?: string; className?: string }) {
  return (
    <section className={cn('flex flex-col gap-1 rounded-md border border-line bg-surface p-3.5', className)}>
      <span className="text-xs text-muted" title={title}>
        {label}
      </span>
      <span className="text-2xl font-semibold tracking-tight">{value}</span>
      {delta && <span className="text-xs">{delta}</span>}
    </section>
  );
}

/** "▲ 18 % ggü. Vorperiode" from current and previous values. */
export function Delta({ current, previous }: { current: number | null; previous: number | null }) {
  const suffix = 'ggü. Vorperiode';
  if (current === null || previous === null) return <span className="text-muted">keine Vergleichswerte</span>;
  if (previous === 0) return <span className="text-muted">{current > 0 ? 'neu in diesem Zeitraum' : 'keine Veränderung'}</span>;
  const change = (current - previous) / previous;
  const pct = new Intl.NumberFormat('de-DE', { maximumFractionDigits: 0 }).format(Math.abs(change * 100));
  if (Math.abs(change) < 0.005) return <span className="text-muted">unverändert {suffix}</span>;
  return change > 0 ? (
    <span className="text-success">
      ▲ {pct} % {suffix}
    </span>
  ) : (
    <span className="text-danger">
      ▼ {pct} % {suffix}
    </span>
  );
}
