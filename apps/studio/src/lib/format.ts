/**
 * Studio-only formatting helpers (durations, timecodes, schedule days, date inputs). Plain dates, times, numbers,
 * byte sizes and relative times come from `@fanout/ui/format`.
 */
import { formatDate, formatNumber, formatTime } from '@fanout/ui/format';

const dec2 = new Intl.NumberFormat('de-DE', { maximumFractionDigits: 2 });

export function formatPercent(ratio: number | null | undefined, digits = 0): string {
  if (ratio === null || ratio === undefined || !Number.isFinite(ratio)) return '—';
  return `${new Intl.NumberFormat('de-DE', { maximumFractionDigits: digits }).format(ratio * 100)} %`;
}

export function formatSigned(n: number | null | undefined): string {
  if (n === null || n === undefined) return '—';
  return `${n > 0 ? '+' : ''}${formatNumber(n)}`;
}

/** Milliseconds → "0:42" or "1:02:03". */
export function formatDuration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms)) return '—';
  const total = Math.round(ms / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const ss = String(s).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

/** Milliseconds → "0:03,2" (with tenths, used for cover frames). */
export function formatTimecode(ms: number): string {
  const tenths = Math.floor((ms % 1000) / 100);
  return `${formatDuration(Math.floor(ms / 1000) * 1000)},${tenths}`;
}

/** Simplified aspect ratio label ("9:16", "16:9", "1:1", otherwise "4:5"-like or decimal). */
export function aspectLabel(width: number | null | undefined, height: number | null | undefined): string | null {
  if (!width || !height) return null;
  const known: [number, string][] = [
    [9 / 16, '9:16'],
    [16 / 9, '16:9'],
    [1, '1:1'],
    [4 / 5, '4:5'],
    [3 / 4, '3:4'],
    [4 / 3, '4:3'],
  ];
  const ratio = width / height;
  for (const [r, label] of known) if (Math.abs(ratio - r) < 0.02) return label;
  return dec2.format(ratio);
}

const weekdayFmt = new Intl.DateTimeFormat('de-DE', { weekday: 'short' });
const shortDateFmt = new Intl.DateTimeFormat('de-DE', { day: '2-digit', month: '2-digit' });

function weekdayShort(value: Date): string {
  return weekdayFmt.format(value).replace('.', '');
}

function formatShortDate(value: string | Date): string {
  return `${shortDateFmt.format(new Date(value))}.`;
}

export function sameDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

/**
 * Day of a schedule: "heute", "morgen", "gestern", "Mo" (within the next days), "Fr 04.12." (this year), else
 * "04.12.2027". Unlike `formatRelative` it names weekdays, which is what planning needs.
 */
export function relativeDay(value: string | Date | null | undefined, now = new Date()): string {
  if (!value) return '—';
  const d = new Date(value);
  if (sameDay(d, now)) return 'heute';
  const tomorrow = new Date(now);
  tomorrow.setDate(now.getDate() + 1);
  if (sameDay(d, tomorrow)) return 'morgen';
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (sameDay(d, yesterday)) return 'gestern';
  const diffDays = (d.getTime() - now.getTime()) / 86_400_000;
  if (diffDays > 0 && diffDays < 6) return weekdayShort(d);
  if (d.getFullYear() === now.getFullYear()) return `${weekdayShort(d)} ${formatShortDate(d)}`;
  return formatDate(d);
}

/** Relative day plus time: "heute 18:00", "morgen 09:00", "Mo 12:00", "Fr 04.12. 17:30", "04.12.2027 17:30". */
export function formatWhen(value: string | Date | null | undefined, now = new Date()): string {
  if (!value) return '—';
  return `${relativeDay(value, now)} ${formatTime(value)}`;
}

/** "MP4, MOV oder WebM" from a list of extensions. */
export function formatList(items: string[], last = 'oder'): string {
  if (items.length <= 1) return items.join('');
  return `${items.slice(0, -1).join(', ')} ${last} ${items[items.length - 1]}`;
}

/** `YYYY-MM-DD` of a local date. */
export function isoDate(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

/** Value for `<input type="date">` and `<input type="time">` from an ISO timestamp (local time). */
export function toLocalInputs(iso: string | null | undefined): { date: string; time: string } {
  if (!iso) return { date: '', time: '' };
  const d = new Date(iso);
  return { date: isoDate(d), time: `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}` };
}

/** Combines local date + time inputs into an RFC 3339 UTC timestamp, or null if incomplete. */
export function fromLocalInputs(date: string, time: string): string | null {
  if (!date || !time) return null;
  const [y, m, d] = date.split('-').map(Number);
  const [hh, mm] = time.split(':').map(Number);
  if (!y || !m || !d || hh === undefined || mm === undefined || Number.isNaN(hh) || Number.isNaN(mm)) return null;
  const local = new Date(y, m - 1, d, hh, mm, 0, 0);
  return toRfc3339(local);
}

/** RFC 3339 UTC without milliseconds (`2026-11-27T17:00:00Z`). */
export function toRfc3339(d: Date): string {
  return `${d.toISOString().slice(0, 19)}Z`;
}

export function initials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  const first = parts[0]?.[0] ?? '?';
  const last = parts.length > 1 ? (parts[parts.length - 1]?.[0] ?? '') : '';
  return (first + last).toUpperCase();
}

export function timeZoneName(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone;
}

const TINT_TOKENS = ['--accent', '--yt', '--tt', '--ig', '--success', '--warning', '--muted', '--danger'];

/**
 * Deterministic placeholder tint derived from an id: a theme colour mixed into the sunken surface, so it
 * works in light and dark mode. `base` picks the surface to mix into (e.g. `black` for the phone preview).
 */
export function tintFor(id: string, base = 'var(--surface-sunken)'): string {
  let hash = 0;
  for (let i = 0; i < id.length; i++) hash = (hash * 31 + id.charCodeAt(i)) | 0;
  const token = TINT_TOKENS[Math.abs(hash) % TINT_TOKENS.length] ?? '--accent';
  return `color-mix(in srgb, var(${token}) 16%, ${base})`;
}
