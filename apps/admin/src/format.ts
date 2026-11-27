/** German formatting helpers. */

const dateFmt = new Intl.DateTimeFormat('de-DE', { day: '2-digit', month: '2-digit', year: 'numeric' });
const dateTimeFmt = new Intl.DateTimeFormat('de-DE', { day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit' });
const shortDateTimeFmt = new Intl.DateTimeFormat('de-DE', { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' });
const timeFmt = new Intl.DateTimeFormat('de-DE', { hour: '2-digit', minute: '2-digit' });
const numberFmt = new Intl.NumberFormat('de-DE');

function parse(iso: string): Date | null {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? null : d;
}

export function formatDate(iso: string | null | undefined): string {
  const d = iso ? parse(iso) : null;
  return d ? dateFmt.format(d) : '—';
}

export function formatDateTime(iso: string | null | undefined): string {
  const d = iso ? parse(iso) : null;
  return d ? dateTimeFmt.format(d) : '—';
}

/** `27.11., 18:00` – compact for tables. */
export function formatShortDateTime(iso: string | null | undefined): string {
  const d = iso ? parse(iso) : null;
  return d ? shortDateTimeFmt.format(d) : '—';
}

export function formatTime(iso: string): string {
  const d = parse(iso);
  return d ? timeFmt.format(d) : '—';
}

export function formatNumber(n: number): string {
  return numberFmt.format(n);
}

function isSameDay(a: Date, b: Date) {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

/** "gerade eben", "vor 5 Min.", "heute, 09:12", "gestern, 17:40", otherwise the date. */
export function formatRelative(iso: string | null | undefined, now = new Date()): string {
  const d = iso ? parse(iso) : null;
  if (!d) return '—';
  const diff = now.getTime() - d.getTime();
  if (diff >= 0 && diff < 60_000) return 'gerade eben';
  if (diff >= 0 && diff < 60 * 60_000) return `vor ${Math.floor(diff / 60_000)} Min.`;
  if (isSameDay(d, now)) return `heute, ${timeFmt.format(d)}`;
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (isSameDay(d, yesterday)) return `gestern, ${timeFmt.format(d)}`;
  return dateFmt.format(d);
}

/** Human duration until a point in time: "18 Std.", "4 Tagen", "12 Min.". */
export function formatDistance(ms: number): string {
  const abs = Math.abs(ms);
  const minutes = Math.round(abs / 60_000);
  if (minutes < 60) return `${Math.max(1, minutes)} Min.`;
  const hours = Math.round(abs / 3_600_000);
  if (hours < 48) return `${hours} Std.`;
  const days = Math.round(abs / 86_400_000);
  return `${days} Tagen`;
}

/** Binary units with German decimals: `38,4 GB`. */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '—';
  const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toLocaleString('de-DE', { minimumFractionDigits: digits, maximumFractionDigits: digits })} ${units[unit]}`;
}

/** Up to two initials for the avatar. */
export function initials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return '?';
  const first = parts[0]?.[0] ?? '';
  const last = parts.length > 1 ? (parts[parts.length - 1]?.[0] ?? '') : '';
  return (first + last).toUpperCase();
}

/** A random password from an unambiguous alphabet. */
export function generatePassword(length = 20): string {
  const alphabet = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789-_!?#+';
  const bytes = new Uint32Array(length);
  crypto.getRandomValues(bytes);
  let out = '';
  for (const b of bytes) out += alphabet[b % alphabet.length];
  return out;
}

export function plural(n: number, one: string, many: string): string {
  return `${formatNumber(n)} ${n === 1 ? one : many}`;
}
