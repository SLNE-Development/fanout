/**
 * German date and number formatting shared by all apps. Every function accepts ISO strings, Date objects or
 * epoch milliseconds and returns "—" for missing or invalid values.
 *
 * Dates in lists are shown relative ("vor 5 Min.") with the exact value from `formatAbsolute` in the `title`
 * attribute – the `RelativeTime` component does both.
 */

export type DateInput = string | number | Date | null | undefined;

const LOCALE = 'de-DE';
const DASH = '—';

const dateFmt = new Intl.DateTimeFormat(LOCALE, { day: '2-digit', month: '2-digit', year: 'numeric' });
const dateTimeFmt = new Intl.DateTimeFormat(LOCALE, { day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit' });
const shortDateTimeFmt = new Intl.DateTimeFormat(LOCALE, { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' });
const dayFmt = new Intl.DateTimeFormat(LOCALE, { day: '2-digit', month: '2-digit' });
const timeFmt = new Intl.DateTimeFormat(LOCALE, { hour: '2-digit', minute: '2-digit' });
const absoluteFmt = new Intl.DateTimeFormat(LOCALE, {
  weekday: 'long',
  day: 'numeric',
  month: 'long',
  year: 'numeric',
  hour: '2-digit',
  minute: '2-digit',
});
const numberFmt = new Intl.NumberFormat(LOCALE);

export function toDate(value: DateInput): Date | null {
  if (value === null || value === undefined || value === '') return null;
  const d = value instanceof Date ? value : new Date(value);
  return Number.isNaN(d.getTime()) ? null : d;
}

function withDate(value: DateInput, fn: (d: Date) => string): string {
  const d = toDate(value);
  return d ? fn(d) : DASH;
}

/** `27.11.2026` */
export function formatDate(value: DateInput): string {
  return withDate(value, (d) => dateFmt.format(d));
}

/** `27.11.2026, 18:00` */
export function formatDateTime(value: DateInput): string {
  return withDate(value, (d) => dateTimeFmt.format(d));
}

/** `27.11., 18:00` – compact for tables. */
export function formatShortDateTime(value: DateInput): string {
  return withDate(value, (d) => shortDateTimeFmt.format(d));
}

/** `27.11.` – day and month without year or trailing comma. */
export function formatDay(value: DateInput): string {
  return withDate(value, (d) => dayFmt.format(d));
}

/** `18:00` */
export function formatTime(value: DateInput): string {
  return withDate(value, (d) => timeFmt.format(d));
}

/** `Mittwoch, 27. November 2026 um 18:00` – the exact value for tooltips. */
export function formatAbsolute(value: DateInput): string {
  return withDate(value, (d) => absoluteFmt.format(d));
}

function isSameDay(a: Date, b: Date) {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

function addDays(d: Date, days: number) {
  const out = new Date(d);
  out.setDate(d.getDate() + days);
  return out;
}

/**
 * Relative to now: "gerade eben", "vor 5 Min.", "in 20 Min.", "heute, 09:12", "gestern, 17:40", "morgen, 08:00",
 * otherwise the short date (with year only when it is not the current one).
 */
export function formatRelative(value: DateInput, now: Date = new Date()): string {
  const d = toDate(value);
  if (!d) return DASH;
  const diff = now.getTime() - d.getTime();
  const abs = Math.abs(diff);
  if (abs < 60_000) return diff >= 0 ? 'gerade eben' : 'gleich';
  if (abs < 60 * 60_000) {
    const minutes = Math.floor(abs / 60_000);
    return diff >= 0 ? `vor ${minutes} Min.` : `in ${minutes} Min.`;
  }
  if (isSameDay(d, now)) return `heute, ${timeFmt.format(d)}`;
  if (isSameDay(d, addDays(now, -1))) return `gestern, ${timeFmt.format(d)}`;
  if (isSameDay(d, addDays(now, 1))) return `morgen, ${timeFmt.format(d)}`;
  return d.getFullYear() === now.getFullYear() ? dayFmt.format(d) : dateFmt.format(d);
}

/** Human span of time: "12 Min.", "18 Std.", "4 Tage". */
export function formatDistance(ms: number): string {
  const abs = Math.abs(ms);
  const minutes = Math.round(abs / 60_000);
  if (minutes < 60) return `${Math.max(1, minutes)} Min.`;
  const hours = Math.round(abs / 3_600_000);
  if (hours < 48) return `${hours} Std.`;
  const days = Math.round(abs / 86_400_000);
  return `${days} ${days === 1 ? 'Tag' : 'Tage'}`;
}

/** `12.345` */
export function formatNumber(n: number | null | undefined, maximumFractionDigits = 0): string {
  if (n === null || n === undefined || !Number.isFinite(n)) return DASH;
  return maximumFractionDigits === 0 ? numberFmt.format(Math.round(n)) : n.toLocaleString(LOCALE, { maximumFractionDigits });
}

function oneDecimal(n: number) {
  return n.toLocaleString(LOCALE, { maximumFractionDigits: n >= 100 ? 0 : 1 });
}

/** Compact counts: `980`, `9.800`, `12,3 Tsd.`, `1,2 Mio.`, `3,4 Mrd.` */
export function formatCompact(n: number | null | undefined): string {
  if (n === null || n === undefined || !Number.isFinite(n)) return DASH;
  const sign = n < 0 ? '-' : '';
  const abs = Math.abs(n);
  if (abs < 10_000) return sign + numberFmt.format(Math.round(abs));
  if (abs < 1_000_000) return `${sign}${oneDecimal(abs / 1_000)} Tsd.`;
  if (abs < 1_000_000_000) return `${sign}${oneDecimal(abs / 1_000_000)} Mio.`;
  return `${sign}${oneDecimal(abs / 1_000_000_000)} Mrd.`;
}

/** Binary units with German decimals: `38,4 GB`. */
export function formatBytes(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes) || bytes < 0) return DASH;
  const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toLocaleString(LOCALE, { minimumFractionDigits: digits, maximumFractionDigits: digits })} ${units[unit]}`;
}

/** `3 Mitglieder`, `1 Mitglied` */
export function plural(n: number, one: string, many: string): string {
  return `${formatNumber(n)} ${n === 1 ? one : many}`;
}
