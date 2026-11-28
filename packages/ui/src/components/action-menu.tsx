import { Menu as BaseMenu } from '@base-ui/react/menu';
import { Fragment, type ReactNode } from 'react';
import { cn } from '../cn';

/** Default trigger look: a quiet icon button. */
export const menuIconTrigger =
  'inline-grid size-7 cursor-pointer place-items-center rounded-sm border border-transparent text-text hover:bg-surface-raised data-[popup-open]:bg-surface-raised [&_svg]:size-4';

/**
 * Dropdown menu (Base UI: roving focus, Escape, typeahead). Compose it with `MenuItem`, `MenuHeader` and
 * `MenuSeparator`, or use `ActionMenu` with a plain list of actions.
 */
export function Menu({
  trigger,
  label,
  triggerClassName = menuIconTrigger,
  disabled,
  align = 'end',
  className,
  children,
}: {
  trigger: ReactNode;
  /** Accessible name of the trigger (required for icon-only triggers). */
  label?: string;
  triggerClassName?: string;
  disabled?: boolean;
  align?: 'start' | 'center' | 'end';
  className?: string;
  children: ReactNode;
}) {
  return (
    <BaseMenu.Root>
      <BaseMenu.Trigger aria-label={label} disabled={disabled} className={triggerClassName}>
        {trigger}
      </BaseMenu.Trigger>
      <BaseMenu.Portal>
        <BaseMenu.Positioner sideOffset={4} align={align} className="z-50 outline-none">
          <BaseMenu.Popup className={cn('min-w-48 rounded-md border border-line bg-surface p-1 text-sm text-text shadow-overlay outline-none', className)}>
            {children}
          </BaseMenu.Popup>
        </BaseMenu.Positioner>
      </BaseMenu.Portal>
    </BaseMenu.Root>
  );
}

export function MenuItem({
  onSelect,
  disabled,
  danger,
  icon,
  hint,
  children,
  className,
}: {
  onSelect: () => void;
  disabled?: boolean;
  danger?: boolean;
  icon?: ReactNode;
  /** Muted text on the right, e.g. a shortcut or why the item is disabled. */
  hint?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <BaseMenu.Item
      onClick={onSelect}
      disabled={disabled}
      className={cn(
        'flex h-7.5 cursor-pointer items-center gap-2 rounded-sm px-2 outline-none select-none data-[disabled]:cursor-default data-[disabled]:opacity-50 data-[highlighted]:bg-surface-raised [&_svg]:size-4 [&_svg]:shrink-0 [&_svg]:text-muted',
        danger && 'text-danger [&_svg]:text-danger',
        className,
      )}
    >
      {icon}
      <span className="min-w-0 flex-1 truncate">{children}</span>
      {hint && <span className="ml-3 text-xs text-muted">{hint}</span>}
    </BaseMenu.Item>
  );
}

/** Non-interactive block at the top of a menu (e.g. the signed-in user). */
export function MenuHeader({ children }: { children: ReactNode }) {
  return <div className="-mx-1 -mt-1 mb-1 border-b border-line px-3 pt-2.5 pb-2.5">{children}</div>;
}

export function MenuSeparator() {
  return <BaseMenu.Separator className="-mx-1 my-1 h-px bg-line" />;
}

export type MenuAction = {
  label: string;
  icon?: ReactNode;
  onSelect: () => void;
  danger?: boolean;
  disabled?: boolean;
  hint?: ReactNode;
  /** Draws a separator above this item. */
  separated?: boolean;
};

/** A menu from a list of actions – the common "⋯" row menu. */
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
    <Menu label={label} trigger={trigger} triggerClassName={cn(menuIconTrigger, triggerClassName)} align={align}>
      {items.map((item) => (
        <Fragment key={item.label}>
          {item.separated && <MenuSeparator />}
          <MenuItem onSelect={item.onSelect} disabled={item.disabled} danger={item.danger} icon={item.icon} hint={item.hint}>
            {item.label}
          </MenuItem>
        </Fragment>
      ))}
    </Menu>
  );
}
