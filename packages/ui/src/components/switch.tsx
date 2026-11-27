import { Switch as BaseSwitch } from '@base-ui/react/switch';
import type { ComponentProps } from 'react';
import { cn } from '../cn';

export function Switch({ className, ...props }: ComponentProps<typeof BaseSwitch.Root>) {
  return (
    <BaseSwitch.Root
      className={cn(
        'relative inline-flex h-[17px] w-[30px] shrink-0 cursor-pointer rounded-full bg-line-strong transition-colors data-[checked]:bg-primary data-[disabled]:cursor-default data-[disabled]:opacity-50',
        className,
      )}
      {...props}
    >
      <BaseSwitch.Thumb className="absolute top-0.5 left-0.5 size-[13px] rounded-full bg-text transition-transform data-[checked]:translate-x-[13px] data-[checked]:bg-primary-foreground" />
    </BaseSwitch.Root>
  );
}
