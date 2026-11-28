import type { ComponentProps, ReactNode } from 'react';
import { cn } from '../cn';

/** Shared field look. Read-only fields (the `readonly` attribute, not `:read-only`, which also matches selects) look locked. */
export const fieldControl =
  'w-full rounded-sm border border-line bg-surface-sunken px-2.5 text-[13px] text-text placeholder:text-muted disabled:opacity-60 aria-invalid:border-danger [&[readonly]]:cursor-default [&[readonly]]:border-dashed [&[readonly]]:bg-transparent [&[readonly]]:text-muted [&[readonly]]:focus-visible:outline-none';

export function Input({ className, ...props }: ComponentProps<'input'>) {
  return <input className={cn(fieldControl, 'h-7.5', className)} {...props} />;
}

export function Textarea({ className, ...props }: ComponentProps<'textarea'>) {
  return <textarea className={cn(fieldControl, 'min-h-24 py-2 leading-relaxed', className)} {...props} />;
}

/** A styled native select – keyboard and screen-reader behaviour come from the platform. */
export function NativeSelect({ className, ...props }: ComponentProps<'select'>) {
  return <select className={cn(fieldControl, 'h-7.5 pr-7', className)} {...props} />;
}

export function Label({ className, ...props }: ComponentProps<'label'>) {
  return <label className={cn('text-[12.5px] font-semibold', className)} {...props} />;
}

/** Label, optional API key hint and control stacked, like the field rows in ResourcepackBuilder. */
export function Field({
  label,
  hint,
  help,
  error,
  htmlFor,
  className,
  children,
}: {
  label: string;
  hint?: string;
  help?: string;
  error?: string;
  htmlFor?: string;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div className={cn('flex min-w-0 flex-col gap-1.5', className)}>
      <div className="flex items-baseline gap-2">
        <Label htmlFor={htmlFor}>{label}</Label>
        {hint && <span className="truncate font-mono text-[11px] text-muted">{hint}</span>}
      </div>
      {children}
      {error ? (
        <p role="alert" className="text-xs text-danger">
          {error}
        </p>
      ) : (
        help && <p className="text-xs text-muted">{help}</p>
      )}
    </div>
  );
}
