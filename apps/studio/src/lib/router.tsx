import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from 'react';
import { useConfirm } from './confirm';

export type SettingsSection = 'account' | 'appearance' | 'templates' | 'hashtags';

export type Route =
  | { name: 'library' }
  | { name: 'composer'; postId: string }
  | { name: 'calendar' }
  | { name: 'analytics' }
  | { name: 'video-analytics'; postId: string }
  | { name: 'assets' }
  | { name: 'settings'; section?: SettingsSection };

type RouterValue = {
  route: Route;
  navigate: (route: Route) => Promise<boolean>;
  /** A screen with unsaved changes registers a guard that reports whether leaving needs confirmation. */
  setGuard: (guard: (() => boolean) | null) => void;
  /** Asks to discard unsaved changes if a guard is active; resolves true when it is fine to continue. */
  confirmLeave: () => Promise<boolean>;
};

const RouterContext = createContext<RouterValue | null>(null);

export function RouterProvider({ children }: { children: ReactNode }) {
  const [route, setRoute] = useState<Route>({ name: 'library' });
  const guard = useRef<(() => boolean) | null>(null);
  const confirm = useConfirm();

  const confirmLeave = useCallback(async () => {
    if (!guard.current?.()) return true;
    return confirm({
      title: 'Ungespeicherte Änderungen',
      description: 'Der Post hat Änderungen, die noch nicht gespeichert sind. Verwerfen und fortfahren?',
      confirmLabel: 'Änderungen verwerfen',
      danger: true,
    });
  }, [confirm]);

  const navigate = useCallback(
    async (next: Route) => {
      if (!(await confirmLeave())) return false;
      guard.current = null;
      setRoute(next);
      return true;
    },
    [confirmLeave],
  );

  const setGuard = useCallback((g: (() => boolean) | null) => {
    guard.current = g;
  }, []);

  const value = useMemo(() => ({ route, navigate, setGuard, confirmLeave }), [route, navigate, setGuard, confirmLeave]);
  return <RouterContext.Provider value={value}>{children}</RouterContext.Provider>;
}

export function useRouter(): RouterValue {
  const ctx = useContext(RouterContext);
  if (!ctx) throw new Error('useRouter outside RouterProvider');
  return ctx;
}
