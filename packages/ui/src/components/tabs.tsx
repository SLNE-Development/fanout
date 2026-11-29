import { Tabs as BaseTabs } from '@base-ui/react/tabs';
import type { ComponentProps, ReactNode } from 'react';
import { cn } from '../cn';

/**
 * Accessible tabs: roving tabindex (only the active tab is in the tab order), arrow keys move focus,
 * Enter/Space activates, and every tab is linked to its panel (`aria-controls` / `aria-labelledby`).
 *
 * ```tsx
 * <Tabs value={tab} onChange={setTab} label="Dock" tabs={[{ value: 'a', label: 'A' }, …]}>
 *   <TabPanel value="a">…</TabPanel>
 * </Tabs>
 * ```
 */
export function Tabs<T extends string>({
  value,
  onChange,
  tabs,
  label,
  className,
  listClassName,
  actions,
  wrap = false,
  children,
}: {
  value: T;
  onChange: (value: T) => void;
  tabs: { value: T; label: ReactNode; disabled?: boolean }[];
  label: string;
  className?: string;
  listClassName?: string;
  /** Rendered next to the tab list (e.g. a close button). */
  actions?: ReactNode;
  /** Let the tabs flow onto a second row instead of overflowing a narrow container. */
  wrap?: boolean;
  children?: ReactNode;
}) {
  return (
    <BaseTabs.Root value={value} onValueChange={(v) => onChange(v as T)} className={cn('flex min-h-0 flex-col', className)}>
      <div className={cn('flex items-center gap-2', listClassName)}>
        <BaseTabs.List aria-label={label} className={cn('flex gap-1', wrap && 'min-w-0 flex-wrap')}>
          {tabs.map((t) => (
            <BaseTabs.Tab
              key={t.value}
              value={t.value}
              disabled={t.disabled}
              className="inline-flex h-6.5 shrink-0 cursor-pointer whitespace-nowrap items-center gap-1.5 rounded-sm border border-transparent bg-transparent px-2.5 text-[12.5px] font-medium text-muted hover:text-text data-[active]:border-line data-[active]:bg-surface-raised data-[active]:font-semibold data-[active]:text-text data-[disabled]:cursor-default data-[disabled]:opacity-50"
            >
              {t.label}
            </BaseTabs.Tab>
          ))}
        </BaseTabs.List>
        {actions && <div className="ml-auto flex items-center gap-1">{actions}</div>}
      </div>
      {children}
    </BaseTabs.Root>
  );
}

/** Content of one tab; hidden (and unmounted unless `keepMounted`) while another tab is active. */
export function TabPanel({ value, className, ...props }: { value: string } & Omit<ComponentProps<typeof BaseTabs.Panel>, 'value'>) {
  return <BaseTabs.Panel value={value} className={cn('min-h-0 outline-none', className)} {...props} />;
}
