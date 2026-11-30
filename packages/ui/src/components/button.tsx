import { cva, type VariantProps } from 'class-variance-authority';
import type { ComponentProps } from 'react';
import { cn } from '../cn';

export const buttonVariants = cva(
  'inline-flex shrink-0 cursor-pointer items-center justify-center gap-1.5 whitespace-nowrap rounded-sm border text-ui font-medium transition-colors disabled:pointer-events-none disabled:opacity-50 [&_svg]:size-4 [&_svg]:shrink-0',
  {
    variants: {
      variant: {
        default: 'border-line bg-surface-raised text-text hover:border-line-strong',
        primary: 'border-transparent bg-primary font-semibold text-primary-foreground hover:brightness-110',
        ghost: 'border-transparent bg-transparent text-text hover:bg-surface-raised',
        link: 'border-transparent bg-transparent text-primary hover:underline',
        /** Outlined destructive action (Trennen, Entfernen, delete icons). */
        danger: 'border-danger/60 bg-transparent text-danger hover:border-danger hover:bg-danger-soft',
        /** Solid destructive action – the final confirmation of something that cannot be undone. */
        'danger-solid': 'border-transparent bg-danger font-semibold text-danger-foreground hover:brightness-110',
      },
      size: {
        default: 'h-7 px-2.5',
        sm: 'h-6 px-2 text-xs',
        lg: 'h-8.5 px-3.5 text-sm',
        icon: 'size-7',
        'icon-sm': 'size-6 [&_svg]:size-3.5',
      },
    },
    defaultVariants: { variant: 'default', size: 'default' },
  },
);

export type ButtonProps = ComponentProps<'button'> & VariantProps<typeof buttonVariants>;

export function Button({ className, variant, size, type = 'button', ...props }: ButtonProps) {
  return <button type={type} className={cn(buttonVariants({ variant, size }), className)} {...props} />;
}
