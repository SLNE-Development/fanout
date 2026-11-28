import { confirmLeave, hasUnsavedChanges } from '@fanout/ui/navigation-guard';
import { type ComponentProps, type MouseEvent, useSyncExternalStore } from 'react';

/**
 * A tiny history-API router. The Hub serves the SPA at `/` with an index.html fallback, so plain paths work
 * (`/users`, `/channels?connected=youtube`, …).
 *
 * Moving to another page asks first while a screen has unsaved changes (`useNavigationGuard`); search-parameter
 * changes on the same page do not.
 */

const listeners = new Set<() => void>();

function emit() {
  for (const listener of listeners) listener();
}

function snapshot() {
  return window.location.pathname + window.location.search;
}

let current = snapshot();

function pathOf(href: string) {
  return new URL(href, window.location.origin).pathname;
}

// Back/forward: the browser has already changed the URL, so put it back while we ask, then go on if confirmed.
window.addEventListener('popstate', () => {
  const target = snapshot();
  if (pathOf(target) !== pathOf(current) && hasUnsavedChanges()) {
    window.history.pushState(null, '', current);
    void confirmLeave().then((ok) => {
      if (ok) go(target, false);
    });
    return;
  }
  current = target;
  emit();
});

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function go(to: string, replace: boolean) {
  if (replace) window.history.replaceState(null, '', to);
  else window.history.pushState(null, '', to);
  current = snapshot();
  emit();
}

/** Navigates client-side. `force` skips the unsaved-changes question (e.g. after the session ended). */
export function navigate(to: string, { replace = false, force = false }: { replace?: boolean; force?: boolean } = {}): void {
  if (to === snapshot()) return;
  if (!force && pathOf(to) !== window.location.pathname && hasUnsavedChanges()) {
    void confirmLeave().then((ok) => {
      if (ok) go(to, replace);
    });
    return;
  }
  go(to, replace);
}

/** Current location; re-renders on navigation. */
export function useLocation(): { pathname: string; search: URLSearchParams } {
  const href = useSyncExternalStore(subscribe, snapshot);
  const url = new URL(href, window.location.origin);
  return { pathname: url.pathname.replace(/\/+$/, '') || '/', search: url.searchParams };
}

/** Replaces one search parameter (null removes it) without adding a history entry. */
export function setSearchParam(name: string, value: string | null, { replace = true }: { replace?: boolean } = {}): void {
  setSearchParams({ [name]: value }, { replace });
}

/** Replaces several search parameters at once (null removes one). */
export function setSearchParams(values: Record<string, string | null>, { replace = true }: { replace?: boolean } = {}): void {
  const url = new URL(window.location.href);
  for (const [name, value] of Object.entries(values)) {
    if (value === null) url.searchParams.delete(name);
    else url.searchParams.set(name, value);
  }
  navigate(url.pathname + url.search, { replace });
}

/** An anchor that navigates client-side on plain left clicks. */
export function Link({ to, onClick, ...props }: Omit<ComponentProps<'a'>, 'href'> & { to: string }) {
  function handleClick(event: MouseEvent<HTMLAnchorElement>) {
    onClick?.(event);
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    navigate(to);
  }
  return <a href={to} onClick={handleClick} {...props} />;
}
