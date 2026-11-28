import type { ComponentProps } from 'react';
import { cn } from '../cn';

const chipBase =
  'inline-flex h-6 items-center gap-1.5 whitespace-nowrap rounded-full border border-line bg-transparent px-2.5 text-xs text-text [&_svg]:size-3.5 [&_svg]:shrink-0';

/** A static pill (tags, scopes, read-only values). */
export function Chip({ className, ...props }: ComponentProps<'span'>) {
  return <span className={cn(chipBase, className)} {...props} />;
}

/** A pill that toggles (filters, multi-select sets); announced as a pressed / not pressed button. */
export function ToggleChip({
  pressed,
  className,
  children,
  ...props
}: Omit<ComponentProps<'button'>, 'type' | 'aria-pressed'> & { pressed: boolean }) {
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
