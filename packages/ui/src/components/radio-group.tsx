import { Radio } from '@base-ui/react/radio';
import { RadioGroup as BaseRadioGroup } from '@base-ui/react/radio-group';
import type { ReactNode } from 'react';
import { cn } from '../cn';

export type RadioOption<T extends string> = { value: T; label: ReactNode; description?: ReactNode; disabled?: boolean };

/**
 * A group of round radio buttons with visible labels (arrow keys move between options). For two or three
 * short choices in a toolbar prefer `Segmented`; use this for sentence-like options in forms.
 */
export function RadioGroup<T extends string>({
  value,
  onChange,
  options,
  disabled,
  readOnly,
  orientation = 'horizontal',
  className,
  'aria-label': ariaLabel,
  'aria-labelledby': ariaLabelledBy,
}: {
  value: T | null;
  onChange: (value: T) => void;
  options: RadioOption<T>[];
  disabled?: boolean;
  readOnly?: boolean;
  orientation?: 'horizontal' | 'vertical';
  className?: string;
  'aria-label'?: string;
  'aria-labelledby'?: string;
}) {
  return (
    <BaseRadioGroup
      value={value}
      onValueChange={(v) => onChange(v as T)}
      disabled={disabled}
      readOnly={readOnly}
      aria-label={ariaLabel}
      aria-labelledby={ariaLabelledBy}
      className={cn('flex gap-x-5 gap-y-2 text-xs', orientation === 'vertical' && 'flex-col', className)}
    >
      {options.map((o) => (
        <label
          key={o.value}
          className={cn('flex cursor-pointer items-start gap-2', (disabled || readOnly || o.disabled) && 'cursor-default', (disabled || o.disabled) && 'opacity-60')}
        >
          <Radio.Root
            value={o.value}
            disabled={o.disabled}
            className="mt-px grid size-4 shrink-0 cursor-[inherit] place-items-center rounded-full border border-line-strong bg-surface-sunken p-0 data-[checked]:border-primary data-[readonly]:border-dashed"
          >
            <Radio.Indicator className="size-2 rounded-full bg-primary data-[unchecked]:hidden" />
          </Radio.Root>
          <span className="flex flex-col gap-0.5">
            <span>{o.label}</span>
            {o.description && <span className="text-muted">{o.description}</span>}
          </span>
        </label>
      ))}
    </BaseRadioGroup>
  );
}
