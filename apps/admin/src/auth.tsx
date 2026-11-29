import { confirmLeave } from '@fanout/ui/navigation-guard';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { createContext, type ReactNode, useContext } from 'react';
import { api, type Me } from './api';
import { navigate } from './router';

/** Permission keys the admin UI gates on. */
export const PERM = {
  adminAccess: 'admin.access',
  userManage: 'user.manage',
  roleManage: 'role.manage',
  channelManage: 'channel.manage',
  auditView: 'audit.view',
  integrationManage: 'integration.manage',
} as const;

const MeContext = createContext<Me | null>(null);

export function MeProvider({ me, children }: { me: Me; children: ReactNode }) {
  return <MeContext.Provider value={me}>{children}</MeContext.Provider>;
}

export function useCurrentUser(): Me {
  const me = useContext(MeContext);
  if (!me) throw new Error('useCurrentUser outside MeProvider');
  return me;
}

export function hasPermission(me: Me, permission: string): boolean {
  return me.permissions.includes(permission);
}

/** `can('user.manage')` for the signed-in user. */
export function useCan(): (permission: string) => boolean {
  const me = useCurrentUser();
  return (permission) => hasPermission(me, permission);
}

/** Ends the session (after asking about unsaved changes), drops all cached data and returns to the login screen. */
export function useLogout() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async () => {
      if (!(await confirmLeave())) return false;
      await api.logout().catch(() => undefined);
      return true;
    },
    onSuccess: (loggedOut) => {
      if (!loggedOut) return;
      queryClient.clear();
      navigate('/login', { replace: true, force: true });
    },
  });
}
