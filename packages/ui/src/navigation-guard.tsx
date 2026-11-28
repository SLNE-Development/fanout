/**
 * Unsaved-changes guard shared by the apps' routers.
 *
 * - A screen calls `useNavigationGuard(dirty)`; while `dirty` is true, closing or reloading the tab warns
 *   (`beforeunload`) and in-app navigation asks first.
 * - A router calls `await confirmLeave()` before it changes the route and only continues on `true`.
 * - `NavigationGuardProvider` (inside `ConfirmProvider`) shows the question with the shared confirm dialog; without it
 *   `window.confirm` is used.
 */
import { type ReactNode, useEffect, useRef } from 'react';
import { type ConfirmOptions, useConfirm } from './components/confirm';

export type LeaveMessage = Pick<ConfirmOptions, 'title' | 'description' | 'confirmLabel' | 'cancelLabel'>;

type Guard = { active: () => boolean; message: () => LeaveMessage | undefined };

const guards = new Set<Guard>();
let ask: ((message: LeaveMessage) => Promise<boolean>) | null = null;

export const DEFAULT_LEAVE_MESSAGE: Required<Omit<LeaveMessage, 'cancelLabel'>> & { cancelLabel: string } = {
  title: 'Ungespeicherte Änderungen',
  description: 'Es gibt Änderungen, die noch nicht gespeichert sind. Verwerfen und die Seite verlassen?',
  confirmLabel: 'Änderungen verwerfen',
  cancelLabel: 'Weiter bearbeiten',
};

/** True when a mounted screen currently has unsaved changes. */
export function hasUnsavedChanges(): boolean {
  for (const g of guards) if (g.active()) return true;
  return false;
}

/** Asks to discard unsaved changes if any screen has some. Resolves true when it is fine to navigate. */
export async function confirmLeave(): Promise<boolean> {
  let guard: Guard | undefined;
  for (const g of guards) {
    if (g.active()) {
      guard = g;
      break;
    }
  }
  if (!guard) return true;
  const message = { ...DEFAULT_LEAVE_MESSAGE, ...guard.message() };
  if (ask) return ask(message);
  return window.confirm(`${message.title}\n\n${typeof message.description === 'string' ? message.description : ''}`);
}

/** Registers an unsaved-changes guard for as long as the calling component is mounted. */
export function useNavigationGuard(when: boolean, message?: LeaveMessage): void {
  const state = useRef({ when, message });
  state.current = { when, message };

  useEffect(() => {
    const guard: Guard = { active: () => state.current.when, message: () => state.current.message };
    guards.add(guard);
    return () => {
      guards.delete(guard);
    };
  }, []);

  useEffect(() => {
    if (!when) return;
    const warn = (event: BeforeUnloadEvent) => {
      event.preventDefault();
      // Older browsers need a return value to show the prompt.
      event.returnValue = '';
    };
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [when]);
}

/** Lets `confirmLeave` use the shared confirm dialog. Place it inside `ConfirmProvider`. */
export function NavigationGuardProvider({ children }: { children: ReactNode }) {
  const confirm = useConfirm();
  useEffect(() => {
    ask = (message) => confirm({ ...message, danger: true });
    return () => {
      ask = null;
    };
  }, [confirm]);
  return <>{children}</>;
}
