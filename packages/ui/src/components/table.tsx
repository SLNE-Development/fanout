import type { ComponentProps } from 'react';
import { cn } from '../cn';

export function Table({ className, ...props }: ComponentProps<'table'>) {
  return <table className={cn('w-full border-collapse text-[12.5px]', className)} {...props} />;
}

export function Th({ className, ...props }: ComponentProps<'th'>) {
  return (
    <th
      className={cn('border-b border-line px-3 py-2.5 text-left text-xs font-semibold whitespace-nowrap text-muted', className)}
      {...props}
    />
  );
}

export function Td({ className, ...props }: ComponentProps<'td'>) {
  return <td className={cn('border-t border-line px-3 py-2.5 align-middle', className)} {...props} />;
}
