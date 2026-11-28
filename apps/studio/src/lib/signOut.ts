import { useConfirm } from '@fanout/ui/components/confirm';
import { confirmLeave } from '@fanout/ui/navigation-guard';
import { useCallback } from 'react';

/**
 * "Abmelden" and "Anderen Hub verbinden" with the same confirmation everywhere. Both end the session on this
 * device; unsaved changes on the current screen are asked about first.
 */
export function useSignOut(logout: () => Promise<void>) {
  const confirm = useConfirm();

  const signOut = useCallback(async () => {
    if (!(await confirmLeave())) return;
    const ok = await confirm({
      title: 'Abmelden?',
      description: 'Der gespeicherte Zugang wird von diesem Gerät gelöscht. Zum Weiterarbeiten meldest du dich erneut an.',
      confirmLabel: 'Abmelden',
      danger: true,
    });
    if (ok) await logout();
  }, [confirm, logout]);

  const switchHub = useCallback(async () => {
    if (!(await confirmLeave())) return;
    const ok = await confirm({
      title: 'Anderen Hub verbinden?',
      description: 'Du wirst von diesem Hub abgemeldet und kannst dich danach mit einem anderen Hub verbinden.',
      confirmLabel: 'Abmelden und wechseln',
    });
    if (ok) await logout();
  }, [confirm, logout]);

  return { signOut, switchHub };
}
