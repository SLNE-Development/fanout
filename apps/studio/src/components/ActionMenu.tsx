import { Menu } from '@base-ui/react/menu';
import { cn } from '@fanout/ui/cn';
import type { ReactNode } from 'react';

export type MenuAction = { label: string; icon?: ReactNode; onSelect: () => void; danger?: boolean; disabled?: boolean };

/** Accessible dropdown menu (keyboard navigation and focus handling from Base UI). */
export function ActionMenu({
  label,
  trigger,
  items,
  triggerClassName,
  align = 'end',
}: {
  label: string;
  trigger: ReactNode;
  items: MenuAction[];
  triggerClassName?: string;
  align?: 'start' | 'center' | 'end';
}) {
  return (
    <Menu.Root>
      <Menu.Trigger
        aria-label={label}
        className={cn(
          'inline-grid size-7 cursor-pointer place-items-center rounded-sm border border-transparent text-text hover:bg-surface-raised data-[popup-open]:bg-surface-raised [&_svg]:size-4',
          triggerClassName,
        )}
      >
        {trigger}
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner sideOffset={4} align={align} className="z-50">
          <Menu.Popup className="min-w-44 rounded-md bg-surface p-1 text-[13px] text-text shadow-overlay outline-none">
            {items.map((item) => (
              <Menu.Item
                key={item.label}
                disabled={item.disabled}
                onClick={item.onSelect}
                className={cn(
                  'flex h-7.5 cursor-pointer items-center gap-2 rounded-sm px-2 outline-none select-none data-[disabled]:cursor-default data-[disabled]:opacity-50 data-[highlighted]:bg-surface-raised [&_svg]:size-4 [&_svg]:text-muted',
                  item.danger && 'text-danger [&_svg]:text-danger',
                )}
              >
                {item.icon}
                {item.label}
              </Menu.Item>
            ))}
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}
