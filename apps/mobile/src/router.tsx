import { type ComponentProps, type MouseEvent, useSyncExternalStore } from 'react';

/**
 * A tiny history-API router for an app that lives under `/m/` (the Hub serves index.html for every path below it).
 * Paths inside the app are written without the base: `navigate('/post/123')` → `/m/post/123`.
 */

export const BASE = '/m';

const listeners = new Set<() => void>();

function snapshot() {
  return window.location.pathname + window.location.search;
}

function emit() {
  for (const listener of listeners) listener();
}

window.addEventListener('popstate', emit);

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** `/post/1` → `/m/post/1`. */
export function href(to: string): string {
  return BASE + (to.startsWith('/') ? to : `/${to}`);
}

export function navigate(to: string, { replace = false }: { replace?: boolean } = {}): void {
  const target = href(to);
  if (target === snapshot()) return;
  // `depth` counts in-app entries, so "back" knows whether there is a screen of ours to return to.
  const depth = ((window.history.state as { depth?: number } | null)?.depth ?? 0) + (replace ? 0 : 1);
  if (replace) window.history.replaceState({ depth }, '', target);
  else window.history.pushState({ depth }, '', target);
  window.scrollTo(0, 0);
  emit();
}

/** Back in history when there is an in-app entry, else to `fallback`. */
export function goBack(fallback = '/'): void {
  const depth = (window.history.state as { depth?: number } | null)?.depth ?? 0;
  if (depth > 0) window.history.back();
  else navigate(fallback, { replace: true });
}

/** Current location inside the app (without `/m`); re-renders on navigation. */
export function useLocation(): { pathname: string; search: URLSearchParams } {
  const full = useSyncExternalStore(subscribe, snapshot);
  const url = new URL(full, window.location.origin);
  let path = url.pathname.startsWith(BASE) ? url.pathname.slice(BASE.length) : url.pathname;
  path = path.replace(/\/+$/, '') || '/';
  return { pathname: path, search: url.searchParams };
}

/** Replaces search parameters (null removes one) without a new history entry. */
export function setSearchParams(values: Record<string, string | null>): void {
  const url = new URL(window.location.href);
  for (const [name, value] of Object.entries(values)) {
    if (value === null) url.searchParams.delete(name);
    else url.searchParams.set(name, value);
  }
  window.history.replaceState(window.history.state, '', url.pathname + url.search);
  emit();
}

/** An anchor that navigates client-side on plain taps/clicks. `to` is an in-app path. */
export function Link({ to, onClick, ...props }: Omit<ComponentProps<'a'>, 'href'> & { to: string }) {
  function handleClick(event: MouseEvent<HTMLAnchorElement>) {
    onClick?.(event);
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    navigate(to);
  }
  return <a href={href(to)} onClick={handleClick} {...props} />;
}
