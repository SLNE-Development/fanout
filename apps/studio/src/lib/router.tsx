import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from 'react';
import { useConfirm } from './confirm';

export type SettingsSection = 'account' | 'appearance' | 'templates' | 'hashtags';

export type Route =
  /** `channelId` shows only posts of that channel. */
  | { name: 'library'; channelId?: string }
  | { name: 'composer'; postId: string }
  /** `date` (`YYYY-MM-DD`) opens the week containing that day. */
  | { name: 'calendar'; date?: string }
  | { name: 'analytics' }
  | { name: 'video-analytics'; postId: string }
  | { name: 'assets' }
  /** `create` opens the "new template" form of the templates/hashtags section. */
  | { name: 'settings'; section?: SettingsSection; create?: boolean };

type RouterValue = {
  route: Route;
  navigate: (route: Route) => Promise<boolean>;
  /** The route right now (for async work that must not act on a stale closure). */
  current: () => Route;
  /** A screen with unsaved changes registers a guard that reports whether leaving needs confirmation. */
  setGuard: (guard: (() => boolean) | null) => void;
  /** Asks to discard unsaved changes if a guard is active; resolves true when it is fine to continue. */
  confirmLeave: () => Promise<boolean>;
};

const RouterContext = createContext<RouterValue | null>(null);

export function RouterProvider({ children }: { children: ReactNode }) {
  const [route, setRoute] = useState<Route>({ name: 'library' });
  const guard = useRef<(() => boolean) | null>(null);
  const routeRef = useRef(route);
  routeRef.current = route;
  const confirm = useConfirm();

  const confirmLeave = useCallback(async () => {
    if (!guard.current?.()) return true;
    return confirm({
      title: 'Ungespeicherte Änderungen',
      description: 'Es gibt Änderungen, die noch nicht gespeichert sind. Verwerfen und fortfahren?',
      confirmLabel: 'Änderungen verwerfen',
      danger: true,
    });
  }, [confirm]);

  const navigate = useCallback(
    async (next: Route) => {
      if (!(await confirmLeave())) return false;
      guard.current = null;
      routeRef.current = next;
      setRoute(next);
      return true;
    },
    [confirmLeave],
  );

  const setGuard = useCallback((g: (() => boolean) | null) => {
    guard.current = g;
  }, []);

  const current = useCallback(() => routeRef.current, []);
  const value = useMemo(() => ({ route, navigate, current, setGuard, confirmLeave }), [route, navigate, current, setGuard, confirmLeave]);
  return <RouterContext.Provider value={value}>{children}</RouterContext.Provider>;
}

export function useRouter(): RouterValue {
  const ctx = useContext(RouterContext);
  if (!ctx) throw new Error('useRouter outside RouterProvider');
  return ctx;
}

/** Same screen with the same parameters (used to decide whether finished background work may navigate). */
export function sameRoute(a: Route, b: Route): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
