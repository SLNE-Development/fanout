import { Select as BaseSelect } from '@base-ui/react/select';
import { Check, ChevronsUpDown } from 'lucide-react';
import type { ReactNode } from 'react';
import { cn } from '../cn';

export type SelectOption<T extends string> = { value: T; label: ReactNode; disabled?: boolean };

/** Popup surface shared by select, combobox and date/time pickers. */
export const popupSurface = 'rounded-md bg-surface p-1 text-[13px] text-text shadow-overlay outline-none';

/** One row in a popup list (select items, combobox items, time slots). */
export const popupItem =
  'flex h-7.5 cursor-pointer items-center gap-2 rounded-sm px-2 outline-none select-none data-[disabled]:cursor-default data-[disabled]:opacity-50 data-[highlighted]:bg-surface-raised';

/**
 * A dropdown for choosing one of a few predefined values, in the workbench look. Keyboard, typeahead and
 * screen-reader behaviour come from Base UI. Pass `id` to connect a `<label htmlFor>`.
 */
export function Select<T extends string>({
  value,
  onChange,
  options,
  placeholder = 'Bitte wählen…',
  disabled,
  readOnly,
  id,
  className,
  'aria-label': ariaLabel,
  'aria-invalid': ariaInvalid,
}: {
  value: T | null;
  onChange: (value: T) => void;
  options: SelectOption<T>[];
  placeholder?: string;
  disabled?: boolean;
  readOnly?: boolean;
  id?: string;
  className?: string;
  'aria-label'?: string;
  'aria-invalid'?: boolean;
}) {
  const items = options.map((o) => ({ value: o.value, label: o.label }));
  return (
    <BaseSelect.Root
      items={items}
      value={value}
      onValueChange={(v) => v !== null && onChange(v as T)}
      disabled={disabled}
      readOnly={readOnly}
      modal={false}
    >
      <BaseSelect.Trigger
        id={id}
        aria-label={ariaLabel}
        aria-invalid={ariaInvalid || undefined}
        className={cn(
          'flex h-7.5 w-full min-w-0 cursor-pointer items-center justify-between gap-2 rounded-sm border border-line bg-surface-sunken pr-1.5 pl-2.5 text-left text-[13px] text-text hover:border-line-strong aria-invalid:border-danger data-[disabled]:cursor-default data-[disabled]:opacity-60 data-[popup-open]:border-line-strong data-[readonly]:cursor-default data-[readonly]:border-dashed data-[readonly]:bg-transparent data-[readonly]:text-muted',
          className,
        )}
      >
        <BaseSelect.Value className="min-w-0 truncate data-[placeholder]:text-muted" placeholder={placeholder} />
        <BaseSelect.Icon className="shrink-0 text-muted">
          <ChevronsUpDown aria-hidden="true" className="size-3.5" />
        </BaseSelect.Icon>
      </BaseSelect.Trigger>
      <BaseSelect.Portal>
        <BaseSelect.Positioner sideOffset={4} alignItemWithTrigger={false} className="z-50 outline-none">
          <BaseSelect.Popup className={cn(popupSurface, 'min-w-[var(--anchor-width)]')}>
            <BaseSelect.List className="max-h-[min(320px,var(--available-height))] overflow-y-auto">
              {options.map((o) => (
                <BaseSelect.Item key={o.value} value={o.value} disabled={o.disabled} className={cn(popupItem, 'relative pr-7')}>
                  <BaseSelect.ItemText className="min-w-0 flex-1 truncate">{o.label}</BaseSelect.ItemText>
                  <BaseSelect.ItemIndicator className="absolute right-2 text-primary">
                    <Check aria-hidden="true" className="size-3.5" />
                  </BaseSelect.ItemIndicator>
                </BaseSelect.Item>
              ))}
            </BaseSelect.List>
          </BaseSelect.Popup>
        </BaseSelect.Positioner>
      </BaseSelect.Portal>
    </BaseSelect.Root>
  );
}
