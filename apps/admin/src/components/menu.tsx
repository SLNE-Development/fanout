import { Menu as BaseMenu } from '@base-ui/react/menu';
import { cn } from '@fanout/ui/cn';
import type { ReactNode } from 'react';

/**
 * Dropdown menu (Base UI: roving focus, Escape, typeahead). `trigger` receives the class to style the button.
 */
export function Menu({
  trigger,
  triggerLabel,
  triggerClassName,
  align = 'end',
  children,
}: {
  trigger: ReactNode;
  triggerLabel?: string;
  triggerClassName?: string;
  align?: 'start' | 'center' | 'end';
  children: ReactNode;
}) {
  return (
    <BaseMenu.Root>
      <BaseMenu.Trigger aria-label={triggerLabel} className={triggerClassName}>
        {trigger}
      </BaseMenu.Trigger>
      <BaseMenu.Portal>
        <BaseMenu.Positioner sideOffset={6} align={align} className="z-50 outline-none">
          <BaseMenu.Popup className="min-w-[200px] rounded-md border border-line bg-surface py-1 text-[13px] text-text shadow-overlay outline-none">
            {children}
          </BaseMenu.Popup>
        </BaseMenu.Positioner>
      </BaseMenu.Portal>
    </BaseMenu.Root>
  );
}

export function MenuItem({
  onClick,
  disabled,
  danger,
  children,
  className,
}: {
  onClick: () => void;
  disabled?: boolean;
  danger?: boolean;
  children: ReactNode;
  className?: string;
}) {
  return (
    <BaseMenu.Item
      onClick={onClick}
      disabled={disabled}
      className={cn(
        'mx-1 flex cursor-pointer items-center gap-2 rounded-sm px-2.5 py-1.5 outline-none select-none data-[disabled]:cursor-default data-[disabled]:opacity-50 data-[highlighted]:bg-surface-raised [&_svg]:size-4 [&_svg]:shrink-0',
        danger && 'text-danger',
        className,
      )}
    >
      {children}
    </BaseMenu.Item>
  );
}

/** Non-interactive heading block inside a menu (e.g. the signed-in user). */
export function MenuHeader({ children }: { children: ReactNode }) {
  return <div className="border-b border-line px-3 pt-1.5 pb-2.5 mb-1">{children}</div>;
}
