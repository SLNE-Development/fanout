import { confirmLeave, type LeaveMessage } from '@fanout/ui/navigation-guard';
import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from 'react';

export type SettingsSection = 'account' | 'appearance' | 'media' | 'templates' | 'hashtags' | 'claude' | 'tokens';

export type Route =
  /** `channelId` shows only posts of that channel. */
  | { name: 'library'; channelId?: string }
  | { name: 'composer'; postId: string }
  /** `date` (`YYYY-MM-DD`) opens the week containing that day. */
  | { name: 'calendar'; date?: string }
  | { name: 'analytics' }
  | { name: 'video-analytics'; postId: string }
  | { name: 'assets' }
  /** Inbox of agent proposals (approval gate). */
  | { name: 'proposals' }
  /** "Aus Clips erstellen": video from several clips with generated music (screens/makeVideo). */
  | { name: 'make-video' }
  /** Recurring formats. */
  | { name: 'series' }
  /** Comments from the platforms; `postId` filters to one post. */
  | { name: 'inbox'; postId?: string }
  /** Trend radar and the idea list. */
  | { name: 'trends'; tab?: 'trends' | 'ideas' }
  /** Things to do by hand (YouTube community posts). */
  | { name: 'tasks' }
  /** `create` opens the "new template" form of the templates/hashtags section. */
  | { name: 'settings'; section?: SettingsSection; create?: boolean };

/**
 * The unsaved-changes question for `useNavigationGuard(dirty, LEAVE_MESSAGE)`. Worded for every way out – another
 * screen, signing out, closing the window.
 */
export const LEAVE_MESSAGE: LeaveMessage = {
  title: 'Ungespeicherte Änderungen',
  description: 'Es gibt Änderungen, die noch nicht gespeichert sind. Verwerfen und fortfahren?',
};

type NavigateOptions = {
  /** Skips the unsaved-changes question (e.g. after the edited post was deleted). */
  force?: boolean;
};

type RouterValue = {
  route: Route;
  /**
   * Changes the screen. Screens with unsaved changes register `useNavigationGuard(dirty)` (`@fanout/ui`); while one
   * is dirty the user is asked first, and the promise resolves false when they stay.
   */
  navigate: (route: Route, options?: NavigateOptions) => Promise<boolean>;
  /** The route right now (for async work that must not act on a stale closure). */
  current: () => Route;
};

const RouterContext = createContext<RouterValue | null>(null);

export function RouterProvider({ children }: { children: ReactNode }) {
  const [route, setRoute] = useState<Route>({ name: 'library' });
  const routeRef = useRef(route);
  routeRef.current = route;
  const navigate = useCallback(
    async (next: Route, options: NavigateOptions = {}) => {
      if (!options.force && !(await confirmLeave())) return false;
      routeRef.current = next;
      setRoute(next);
      return true;
    },
    [],
  );

  const current = useCallback(() => routeRef.current, []);
  const value = useMemo(() => ({ route, navigate, current }), [route, navigate, current]);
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
