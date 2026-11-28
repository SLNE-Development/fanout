import { useEffect, useState } from 'react';
import { type DateInput, formatAbsolute, formatRelative, toDate } from '../format';

const listeners = new Set<() => void>();
let ticker: number | undefined;

/** One shared minute tick for all relative times on the page. */
function useMinuteTick() {
  const [, setTick] = useState(0);
  useEffect(() => {
    const listener = () => setTick((t) => t + 1);
    listeners.add(listener);
    if (ticker === undefined) ticker = window.setInterval(() => listeners.forEach((l) => l()), 60_000);
    return () => {
      listeners.delete(listener);
      if (listeners.size === 0 && ticker !== undefined) {
        window.clearInterval(ticker);
        ticker = undefined;
      }
    };
  }, []);
}

/** "vor 5 Min." with the exact date and time as tooltip; refreshes every minute. */
export function RelativeTime({ value, fallback = '—', className }: { value: DateInput; fallback?: string; className?: string }) {
  useMinuteTick();
  const d = toDate(value);
  if (!d) return <span className={className}>{fallback}</span>;
  return (
    <time dateTime={d.toISOString()} title={formatAbsolute(d)} className={className}>
      {formatRelative(d)}
    </time>
  );
}
