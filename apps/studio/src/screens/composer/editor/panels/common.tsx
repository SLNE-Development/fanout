import { cn } from '@fanout/ui/cn';
import { Slider } from '@fanout/ui/components/slider';
import type { ReactNode } from 'react';

export function PanelSection({ title, actions, children, className }: { title: string; actions?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={cn('flex flex-col gap-2.5 border-b border-line px-3.5 py-3 last:border-b-0', className)}>
      <div className="flex items-center gap-2">
        <h3 className="text-ui font-semibold">{title}</h3>
        {actions && <div className="ml-auto flex items-center gap-1.5">{actions}</div>}
      </div>
      {children}
    </section>
  );
}

/** A labelled slider row with the current value on the right. */
export function SliderRow({
  label,
  value,
  min,
  max,
  step,
  format,
  onChange,
  disabled,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  format: (v: number) => string;
  onChange: (v: number) => void;
  disabled?: boolean;
}) {
  return (
    <div className="flex flex-col gap-0.5">
      <div className="flex items-center justify-between text-xs">
        <span className="text-muted">{label}</span>
        <span className="font-mono">{format(value)}</span>
      </div>
      <Slider value={value} min={min} max={max} step={step} onChange={onChange} disabled={disabled} aria-label={label} valueText={format} />
    </div>
  );
}

export function Hint({ children }: { children: ReactNode }) {
  return <p className="text-micro text-muted">{children}</p>;
}

export const formatSeconds = (ms: number) => `${(ms / 1000).toLocaleString('de-DE', { maximumFractionDigits: 1 })} s`;
export const formatDb = (db: number) => `${db > 0 ? '+' : ''}${db.toLocaleString('de-DE', { maximumFractionDigits: 1 })} dB`;
export const formatPercent = (v: number) => `${Math.round(v * 100)} %`;
