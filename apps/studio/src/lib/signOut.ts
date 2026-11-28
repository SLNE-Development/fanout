import { useCallback } from 'react';
import { useConfirm } from './confirm';

/**
 * "Abmelden" and "Anderen Hub verbinden" with the same confirmation everywhere. Both end the session on this
 * device; `confirmLeave` (from the router) first asks about unsaved changes where there can be any.
 */
export function useSignOut(logout: () => Promise<void>, confirmLeave?: () => Promise<boolean>) {
  const confirm = useConfirm();

  const signOut = useCallback(async () => {
    if (confirmLeave && !(await confirmLeave())) return;
    const ok = await confirm({
      title: 'Abmelden?',
      description: 'Der gespeicherte Zugang wird von diesem Gerät gelöscht. Zum Weiterarbeiten meldest du dich erneut an.',
      confirmLabel: 'Abmelden',
      danger: true,
    });
    if (ok) await logout();
  }, [confirm, confirmLeave, logout]);

  const switchHub = useCallback(async () => {
    if (confirmLeave && !(await confirmLeave())) return;
    const ok = await confirm({
      title: 'Anderen Hub verbinden?',
      description: 'Du wirst von diesem Hub abgemeldet und kannst dich danach mit einem anderen Hub verbinden.',
      confirmLabel: 'Abmelden und wechseln',
    });
    if (ok) await logout();
  }, [confirm, confirmLeave, logout]);

  return { signOut, switchHub };
}
