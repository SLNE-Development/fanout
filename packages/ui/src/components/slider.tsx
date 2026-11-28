import { Slider as BaseSlider } from '@base-ui/react/slider';
import { cn } from '../cn';

/**
 * A single-value slider. `onChange` fires while dragging, `onCommit` once the user lets go (pointer up or a
 * keyboard step), which is where expensive work or saving belongs.
 */
export function Slider({
  value,
  onChange,
  onCommit,
  min = 0,
  max = 100,
  step = 1,
  disabled,
  className,
  'aria-label': ariaLabel,
  valueText,
}: {
  value: number;
  onChange?: (value: number) => void;
  onCommit?: (value: number) => void;
  min?: number;
  max?: number;
  step?: number;
  disabled?: boolean;
  className?: string;
  'aria-label'?: string;
  /** Human-readable value for screen readers, e.g. a timecode. */
  valueText?: (value: number) => string;
}) {
  const single = (v: number | readonly number[]) => (Array.isArray(v) ? (v[0] ?? 0) : (v as number));
  return (
    <BaseSlider.Root
      value={value}
      min={min}
      max={max}
      step={step}
      disabled={disabled}
      onValueChange={(v) => onChange?.(single(v))}
      onValueCommitted={(v) => onCommit?.(single(v))}
      className={cn('min-w-0', className)}
    >
      <BaseSlider.Control className="flex w-full touch-none items-center py-2 select-none data-[disabled]:opacity-50">
        <BaseSlider.Track className="relative h-1 w-full rounded-full bg-line select-none">
          <BaseSlider.Indicator className="rounded-full bg-primary select-none" />
          <BaseSlider.Thumb
            aria-label={ariaLabel}
            getAriaValueText={valueText ? (_formatted, v) => valueText(v) : undefined}
            className="size-3.5 rounded-full border-2 border-primary bg-surface shadow-[0_0_0_1px_var(--line)] select-none has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-2 has-[:focus-visible]:outline-primary data-[dragging]:scale-110"
          />
        </BaseSlider.Track>
      </BaseSlider.Control>
    </BaseSlider.Root>
  );
}
