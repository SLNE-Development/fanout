import { cva, type VariantProps } from 'class-variance-authority';
import type { ComponentProps } from 'react';
import { cn } from '../cn';

const badgeVariants = cva(
  'inline-flex h-5 items-center gap-1.5 whitespace-nowrap rounded-full border border-current px-2 text-[11px] font-semibold',
  {
    variants: {
      tone: {
        muted: 'text-muted',
        accent: 'text-primary',
        success: 'text-success',
        warning: 'text-warning',
        danger: 'text-danger',
      },
    },
    defaultVariants: { tone: 'muted' },
  },
);

export type BadgeTone = NonNullable<VariantProps<typeof badgeVariants>['tone']>;

export function Badge({ className, tone, ...props }: ComponentProps<'span'> & VariantProps<typeof badgeVariants>) {
  return <span className={cn(badgeVariants({ tone }), className)} {...props} />;
}
