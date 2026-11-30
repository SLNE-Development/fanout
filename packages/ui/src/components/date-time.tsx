import { Autocomplete } from '@base-ui/react/autocomplete';
import { Popover } from '@base-ui/react/popover';
import { CalendarDays, ChevronLeft, ChevronRight, Clock } from 'lucide-react';
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { cn } from '../cn';
import { fieldControl } from './input';
import { popupItem, popupSurface } from './select';

// ---------------------------------------------------------------------------------------------------------
// Helpers (local dates as `YYYY-MM-DD`, times as `HH:MM`)
// ---------------------------------------------------------------------------------------------------------

const WEEKDAYS = ['Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa', 'So'];
const monthFmt = new Intl.DateTimeFormat('de-DE', { month: 'long', year: 'numeric' });
const longFmt = new Intl.DateTimeFormat('de-DE', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
const shortFmt = new Intl.DateTimeFormat('de-DE', { weekday: 'short', day: '2-digit', month: '2-digit', year: 'numeric' });

function pad(n: number): string {
  return String(n).padStart(2, '0');
}

export function toIsoDate(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

export function parseIsoDate(value: string | null | undefined): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value ?? '');
  if (!m) return null;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  return Number.isNaN(d.getTime()) ? null : d;
}

/** "9" → "09:00", "930" → "09:30", "9:5" → "09:05", "18.30" → "18:30"; null if it is no valid time. */
export function parseTime(raw: string): string | null {
  const value = raw.trim().replace(/\s*uhr$/i, '');
  if (!value) return null;
  let h: number;
  let m: number;
  const sep = /^(\d{1,2})[:.,h](\d{1,2})$/.exec(value);
  if (sep) {
    h = Number(sep[1]);
    m = Number(sep[2]!.length === 1 ? `0${sep[2]}` : sep[2]);
  } else if (/^\d{1,4}$/.test(value)) {
    if (value.length <= 2) {
      h = Number(value);
      m = 0;
    } else {
      h = Number(value.slice(0, value.length - 2));
      m = Number(value.slice(-2));
    }
  } else return null;
  if (h > 23 || m > 59) return null;
  return `${pad(h)}:${pad(m)}`;
}

function addDays(d: Date, n: number): Date {
  const x = new Date(d);
  x.setDate(x.getDate() + n);
  return x;
}

function sameDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

function startOfGrid(month: Date): Date {
  const first = new Date(month.getFullYear(), month.getMonth(), 1);
  return addDays(first, -((first.getDay() + 6) % 7));
}

// ---------------------------------------------------------------------------------------------------------
// Month grid
// ---------------------------------------------------------------------------------------------------------

/**
 * Keyboard-accessible month grid: arrows move by day/week, PageUp/PageDown by month, Home/End to the week's
 * start/end, Enter or Space selects. Days before `min` are disabled. `highlighted` tints a range (e.g. the
 * visible week), `marked` underlines days with content and adds `markedLabel` to their accessible name.
 */
export function MonthGrid({
  value,
  onSelect,
  min,
  highlighted,
  marked,
  markedLabel = 'mit Einträgen',
  initialFocus,
  onMonthChange,
  className,
}: {
  value: Date | null;
  onSelect: (date: Date) => void;
  min?: Date | null;
  highlighted?: (date: Date) => boolean;
  marked?: (date: Date) => boolean;
  markedLabel?: string;
  /** Day that has keyboard focus (and whose month is shown) first when there is no `value`. */
  initialFocus?: Date;
  /** Called with the first day of the shown month whenever it changes (also initially). */
  onMonthChange?: (month: Date) => void;
  className?: string;
}) {
  const today = new Date();
  const [focus, setFocus] = useState<Date>(() => value ?? initialFocus ?? today);
  const [month, setMonth] = useState(() => new Date(focus.getFullYear(), focus.getMonth(), 1));
  const grid = useRef<HTMLDivElement>(null);
  const keyboard = useRef(false);
  const minDay = min ? new Date(min.getFullYear(), min.getMonth(), min.getDate()) : null;
  const monthKey = month.getTime();
  const onMonthChangeRef = useRef(onMonthChange);
  onMonthChangeRef.current = onMonthChange;

  useEffect(() => {
    onMonthChangeRef.current?.(new Date(monthKey));
  }, [monthKey]);

  useEffect(() => {
    // Follow keyboard navigation (also across months); the first focus comes from the surrounding popover.
    if (!keyboard.current) return;
    grid.current?.querySelector<HTMLButtonElement>('[data-focus-day]')?.focus();
  }, [focus]);

  const moveFocus = (d: Date) => {
    keyboard.current = true;
    setFocus(d);
    if (d.getMonth() !== month.getMonth() || d.getFullYear() !== month.getFullYear()) setMonth(new Date(d.getFullYear(), d.getMonth(), 1));
  };

  const onKey = (e: KeyboardEvent) => {
    const map: Record<string, () => Date> = {
      ArrowLeft: () => addDays(focus, -1),
      ArrowRight: () => addDays(focus, 1),
      ArrowUp: () => addDays(focus, -7),
      ArrowDown: () => addDays(focus, 7),
      Home: () => addDays(focus, -((focus.getDay() + 6) % 7)),
      End: () => addDays(focus, 6 - ((focus.getDay() + 6) % 7)),
      PageUp: () => new Date(focus.getFullYear(), focus.getMonth() - 1, Math.min(focus.getDate(), 28)),
      PageDown: () => new Date(focus.getFullYear(), focus.getMonth() + 1, Math.min(focus.getDate(), 28)),
    };
    const next = map[e.key];
    if (!next) return;
    e.preventDefault();
    moveFocus(next());
  };

  const start = startOfGrid(month);
  const shift = (n: number) => {
    const m = new Date(month.getFullYear(), month.getMonth() + n, 1);
    setMonth(m);
    setFocus(new Date(m.getFullYear(), m.getMonth(), Math.min(focus.getDate(), 28)));
  };

  return (
    <div className={cn('flex w-[232px] flex-col gap-1.5', className)}>
      <div className="flex items-center justify-between">
        <span className="pl-1 text-[13px] font-semibold capitalize" aria-live="polite">
          {monthFmt.format(month)}
        </span>
        <span className="flex gap-0.5">
          <button type="button" aria-label="Vorheriger Monat" onClick={() => shift(-1)} className="grid size-6.5 cursor-pointer place-items-center rounded-sm text-muted hover:bg-surface-raised hover:text-text">
            <ChevronLeft aria-hidden="true" className="size-4" />
          </button>
          <button type="button" aria-label="Nächster Monat" onClick={() => shift(1)} className="grid size-6.5 cursor-pointer place-items-center rounded-sm text-muted hover:bg-surface-raised hover:text-text">
            <ChevronRight aria-hidden="true" className="size-4" />
          </button>
        </span>
      </div>
      <div ref={grid} role="grid" aria-label={monthFmt.format(month)} onKeyDown={onKey} className="flex flex-col gap-0.5 text-center text-[12px]">
        <div role="row" className="grid grid-cols-7 gap-0.5">
          {WEEKDAYS.map((d) => (
            <span key={d} role="columnheader" className="grid h-6 place-items-center text-[10.5px] font-semibold text-muted">
              {d}
            </span>
          ))}
        </div>
        {Array.from({ length: 6 }, (_, week) => (
          <div key={week} role="row" className="grid grid-cols-7 gap-0.5">
            {Array.from({ length: 7 }, (_, i) => {
              const d = addDays(start, week * 7 + i);
              const selected = !!value && sameDay(d, value);
              const isFocus = sameDay(d, focus);
              const disabled = !!minDay && d < minDay;
              const isMarked = marked?.(d) ?? false;
              return (
                <span key={i} role="gridcell" aria-selected={selected}>
                  <button
                    type="button"
                    tabIndex={isFocus ? 0 : -1}
                    data-focus-day={isFocus ? '' : undefined}
                    disabled={disabled}
                    aria-label={`${longFmt.format(d)}${isMarked ? `, ${markedLabel}` : ''}`}
                    aria-current={sameDay(d, today) ? 'date' : undefined}
                    onClick={() => onSelect(d)}
                    onFocus={() => !isFocus && setFocus(d)}
                    className={cn(
                      'grid h-7 w-full cursor-pointer place-items-center rounded-sm border-0 bg-transparent p-0 text-text hover:bg-surface-raised disabled:cursor-default disabled:text-muted disabled:opacity-40 disabled:hover:bg-transparent',
                      d.getMonth() !== month.getMonth() && 'text-muted',
                      highlighted?.(d) && 'bg-surface-raised',
                      isMarked && 'shadow-[inset_0_-2px_0_var(--accent)]',
                      sameDay(d, today) && 'font-semibold text-primary',
                      selected && 'bg-primary font-semibold text-primary-foreground hover:bg-primary',
                    )}
                  >
                    {d.getDate()}
                  </button>
                </span>
              );
            })}
          </div>
        ))}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------------------------------------
// Date picker
// ---------------------------------------------------------------------------------------------------------

/** A button showing the chosen date that opens a month grid. `value` / `onChange` use `YYYY-MM-DD`. */
export function DatePicker({
  value,
  onChange,
  min,
  id,
  disabled,
  readOnly,
  placeholder = 'Datum wählen',
  className,
  'aria-label': ariaLabel,
}: {
  value: string;
  onChange: (value: string) => void;
  min?: string | Date | null;
  id?: string;
  disabled?: boolean;
  readOnly?: boolean;
  placeholder?: string;
  className?: string;
  'aria-label'?: string;
}) {
  const [open, setOpen] = useState(false);
  const date = parseIsoDate(value);
  const minDate = typeof min === 'string' ? parseIsoDate(min) : (min ?? null);
  const locked = disabled || readOnly;
  return (
    <Popover.Root open={open && !locked} onOpenChange={(o) => setOpen(o)}>
      <Popover.Trigger
        id={id}
        disabled={disabled}
        aria-label={ariaLabel ? `${ariaLabel}${date ? `: ${longFmt.format(date)}` : ''}` : undefined}
        aria-readonly={readOnly || undefined}
        className={cn(
          fieldControl,
          'flex h-7.5 cursor-pointer items-center gap-2 text-left hover:border-line-strong disabled:cursor-default data-[popup-open]:border-line-strong',
          readOnly && 'cursor-default border-dashed bg-transparent text-muted hover:border-line',
          className,
        )}
      >
        <CalendarDays aria-hidden="true" className="size-3.5 shrink-0 text-muted" />
        <span className={cn('min-w-0 flex-1 truncate', !date && 'text-muted')}>{date ? shortFmt.format(date) : placeholder}</span>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner sideOffset={4} align="start" className="z-50">
          <Popover.Popup
            className={cn(popupSurface, 'p-2.5')}
            initialFocus={() => document.querySelector<HTMLElement>('[data-date-picker-popup] [data-focus-day]') ?? true}
            data-date-picker-popup=""
          >
            <MonthGrid
              value={date}
              min={minDate}
              onSelect={(d) => {
                onChange(toIsoDate(d));
                setOpen(false);
              }}
            />
            <div className="mt-2 flex justify-between border-t border-line pt-2">
              <button
                type="button"
                className="cursor-pointer rounded-sm px-1.5 py-0.5 text-xs text-primary hover:underline"
                onClick={() => {
                  onChange(toIsoDate(new Date()));
                  setOpen(false);
                }}
              >
                Heute
              </button>
              <Popover.Close className="cursor-pointer rounded-sm px-1.5 py-0.5 text-xs text-muted hover:text-text">Schließen</Popover.Close>
            </div>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

// ---------------------------------------------------------------------------------------------------------
// Time picker
// ---------------------------------------------------------------------------------------------------------

/**
 * A time field: type freely ("930", "9:30", "18.15") or pick a slot from the list. `onChange` receives
 * `HH:MM` once the text is a valid time (or `''` when cleared); invalid text is reverted on blur.
 */
export function TimePicker({
  value,
  onChange,
  step = 15,
  id,
  disabled,
  readOnly,
  className,
  'aria-label': ariaLabel,
}: {
  value: string;
  onChange: (value: string) => void;
  /** Minutes between suggested slots. */
  step?: number;
  id?: string;
  disabled?: boolean;
  readOnly?: boolean;
  className?: string;
  'aria-label'?: string;
}) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  // Opening the list on the current value shows every slot; once the user types, only matching ones. Without this
  // a fully typed time ("20:00") listed all 96 slots from 00:00 on, covering the buttons below the field.
  const [typed, setTyped] = useState(false);
  const slots = useMemo(() => {
    const list: string[] = [];
    for (let m = 0; m < 24 * 60; m += step) list.push(`${pad(Math.floor(m / 60))}:${pad(m % 60)}`);
    return list;
  }, [step]);

  const change = (next: string) => {
    setText(next);
    if (!next.trim()) onChange('');
    else {
      const parsed = /^\d{1,2}[:.]\d{2}$/.test(next.trim()) ? parseTime(next) : null;
      if (parsed) onChange(parsed);
    }
  };

  const commit = () => {
    const parsed = parseTime(text);
    if (parsed) {
      setText(parsed);
      if (parsed !== value) onChange(parsed);
    } else if (!text.trim()) onChange('');
    else setText(value);
  };

  return (
    <Autocomplete.Root
      items={slots}
      value={text}
      onValueChange={change}
      onOpenChange={(open) => open && setTyped(false)}
      openOnInputClick={!readOnly}
      readOnly={readOnly}
      disabled={disabled}
      filter={(item: string, query: string) => {
        const q = query.trim().replace('.', ':');
        if (!q || (!typed && parseTime(q) === q)) return true;
        return item.startsWith(q.length === 1 ? `0${q}` : q) || item.startsWith(q);
      }}
    >
      <div className={cn('relative', className)}>
        <Clock aria-hidden="true" className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted" />
        <Autocomplete.Input
          id={id}
          aria-label={ariaLabel}
          inputMode="numeric"
          placeholder="hh:mm"
          readOnly={readOnly}
          onInput={() => setTyped(true)}
          onBlur={commit}
          onKeyDown={(e) => e.key === 'Enter' && commit()}
          className={cn(fieldControl, 'h-7.5 pl-7.5 font-mono')}
        />
      </div>
      <Autocomplete.Portal>
        <Autocomplete.Positioner sideOffset={4} align="start" className="z-50 outline-none">
          <Autocomplete.Popup className={cn(popupSurface, 'w-[var(--anchor-width)] min-w-28')}>
            <Autocomplete.List className="max-h-[min(240px,var(--available-height))] overflow-y-auto outline-none">
              {(slot: string) => (
                <Autocomplete.Item key={slot} value={slot} className={cn(popupItem, 'font-mono', slot === value && 'font-semibold text-primary')}>
                  {slot}
                </Autocomplete.Item>
              )}
            </Autocomplete.List>
          </Autocomplete.Popup>
        </Autocomplete.Positioner>
      </Autocomplete.Portal>
    </Autocomplete.Root>
  );
}
