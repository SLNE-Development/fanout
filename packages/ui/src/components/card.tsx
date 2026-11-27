import type { ComponentProps, ReactNode } from 'react';
import { cn } from '../cn';

export function Card({ className, ...props }: ComponentProps<'section'>) {
  return <section className={cn('rounded-md border border-line bg-surface', className)} {...props} />;
}

export function CardHeader({
  title,
  meta,
  actions,
  className,
}: {
  title: ReactNode;
  meta?: ReactNode;
  actions?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn('flex items-center gap-2.5 px-3.5 py-3', className)}>
      <h2 className="text-[15px] font-semibold">{title}</h2>
      {meta && <span className="text-xs text-muted">{meta}</span>}
      {actions && <div className="ml-auto flex items-center gap-2">{actions}</div>}
    </div>
  );
}

export function CardBody({ className, ...props }: ComponentProps<'div'>) {
  return <div className={cn('border-t border-line p-3.5', className)} {...props} />;
}

/** A hairline-separated row inside a card. */
export function CardRow({ className, ...props }: ComponentProps<'div'>) {
  return <div className={cn('flex min-w-0 items-center gap-3 border-t border-line px-3.5 py-2.5', className)} {...props} />;
}
