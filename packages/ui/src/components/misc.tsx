import type { ComponentProps, ReactNode } from 'react';
import { cn } from '../cn';

export type Platform = 'youtube' | 'tiktok' | 'instagram';

export const PLATFORM_LABEL: Record<Platform, string> = { youtube: 'YouTube', tiktok: 'TikTok', instagram: 'Instagram' };

const DOT: Record<Platform, string> = { youtube: 'bg-yt', tiktok: 'bg-tt', instagram: 'bg-ig' };

/** The platform marker: a coloured dot plus the name, never the platform's own logo. */
export function PlatformDot({ platform, label, className }: { platform: Platform; label?: ReactNode | false; className?: string }) {
  return (
    <span className={cn('inline-flex items-center gap-1.5 whitespace-nowrap', className)}>
      <span aria-hidden="true" className={cn('size-2 shrink-0 rounded-full', DOT[platform])} />
      {label === false ? <span className="sr-only">{PLATFORM_LABEL[platform]}</span> : <span>{label ?? PLATFORM_LABEL[platform]}</span>}
    </span>
  );
}

/** The Fanout mark: one point fanning out into three. `hub` draws the outlined variant used for the server. */
export function BrandMark({ size = 24, hub = false, className }: { size?: number; hub?: boolean; className?: string }) {
  const ink = hub ? 'var(--accent)' : 'var(--accent-contrast)';
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true" className={cn('shrink-0', className)}>
      {hub ? (
        <>
          <rect width="64" height="64" rx="10" fill="var(--surface)" />
          <rect x="1.5" y="1.5" width="61" height="61" rx="9" fill="none" stroke="var(--accent)" strokeWidth="3" />
        </>
      ) : (
        <rect width="64" height="64" rx="10" fill="var(--accent)" />
      )}
      <g stroke={ink} strokeWidth="5" strokeLinecap="round" fill="none">
        <path d="M19 32 44 17" />
        <path d="M19 32h25" />
        <path d="M19 32l25 15" />
      </g>
      <circle cx="18" cy="32" r="7" fill={ink} />
      <circle cx="46" cy="17" r="4.5" fill={ink} />
      <circle cx="46" cy="32" r="4.5" fill={ink} />
      <circle cx="46" cy="47" r="4.5" fill={ink} />
    </svg>
  );
}

export function Progress({ value, className, label }: { value: number; className?: string; label?: string }) {
  const pct = Math.max(0, Math.min(100, value));
  return (
    <div
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(pct)}
      className={cn('h-1 overflow-hidden rounded-full bg-line', className)}
    >
      <div className="h-full rounded-full bg-primary" style={{ width: `${pct}%` }} />
    </div>
  );
}

export function Kbd({ className, ...props }: ComponentProps<'kbd'>) {
  return <kbd className={cn('rounded-[3px] border border-line bg-surface px-1.5 font-mono text-[11px] text-muted', className)} {...props} />;
}

/** Small uppercase section label used in sidebars. */
export function SectionLabel({ className, ...props }: ComponentProps<'div'>) {
  return <div className={cn('px-3 pt-3.5 pb-1.5 text-[11px] font-semibold tracking-wider text-muted uppercase', className)} {...props} />;
}

/** A segmented control; each option is a real radio button for keyboard and screen readers. */
export function Segmented<T extends string>({
  value,
  onChange,
  options,
  name,
  label,
  className,
}: {
  value: T;
  onChange: (value: T) => void;
  options: { value: T; label: ReactNode }[];
  name: string;
  label?: string;
  className?: string;
}) {
  return (
    <div role="radiogroup" aria-label={label} className={cn('inline-flex gap-0.5 rounded-[5px] border border-line bg-surface-sunken p-0.5', className)}>
      {options.map((o) => (
        <label
          key={o.value}
          className={cn(
            'relative inline-flex h-6 cursor-pointer items-center gap-1.5 rounded-[3px] px-2.5 text-xs whitespace-nowrap text-muted has-focus-visible:outline-2 has-focus-visible:outline-primary',
            o.value === value && 'bg-surface-raised font-semibold text-text shadow-[0_0_0_1px_var(--line)]',
          )}
        >
          <input type="radio" name={name} className="sr-only" checked={o.value === value} onChange={() => onChange(o.value)} />
          {o.label}
        </label>
      ))}
    </div>
  );
}

/** Empty state with an icon, a title and an optional action. */
export function EmptyState({
  icon,
  title,
  description,
  action,
}: {
  icon: ReactNode;
  title: string;
  description?: string;
  action?: ReactNode;
}) {
  return (
    <div className="flex flex-col items-center gap-2 px-6 py-12 text-center">
      <div className="text-muted [&_svg]:size-8">{icon}</div>
      <p className="text-[15px] font-semibold">{title}</p>
      {description && <p className="max-w-sm text-xs text-muted">{description}</p>}
      {action && <div className="mt-2">{action}</div>}
    </div>
  );
}
