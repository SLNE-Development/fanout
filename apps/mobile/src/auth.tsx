import { useMutation, useQueryClient } from '@tanstack/react-query';
import { createContext, type ReactNode, useContext } from 'react';
import { api, type Me, type Post } from './api';
import { navigate } from './router';

const MeContext = createContext<Me | null>(null);

export function MeProvider({ me, children }: { me: Me; children: ReactNode }) {
  return <MeContext.Provider value={me}>{children}</MeContext.Provider>;
}

export function useMe(): Me {
  const me = useContext(MeContext);
  if (!me) throw new Error('useMe outside MeProvider');
  return me;
}

/** Held globally, or on every given channel (posts without channels need the global permission) – like the Hub. */
export function canOnAll(me: Me, permission: string, channelIds: string[]): boolean {
  if (me.is_admin || me.permissions.includes(permission)) return true;
  if (channelIds.length === 0) return false;
  return channelIds.every((id) => me.channel_permissions[id]?.includes(permission));
}

/** Held anywhere (globally or on at least one channel). */
export function canAnywhere(me: Me, permission: string): boolean {
  return me.is_admin || me.permissions.includes(permission) || Object.values(me.channel_permissions).some((p) => p.includes(permission));
}

export function canApprove(me: Me, post: Post): boolean {
  return canOnAll(me, 'post.approve', post.targets.map((t) => t.channel.id));
}

/** Edit rights on the post (needed to resolve comments). */
export function canEdit(me: Me, post: Post): boolean {
  const channels = post.targets.map((t) => t.channel.id);
  return (post.created_by.id === me.id && canOnAll(me, 'post.edit.own', channels)) || canOnAll(me, 'post.edit.any', channels);
}

export function useLogout() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: () => api.logout().catch(() => undefined),
    onSuccess: () => {
      queryClient.clear();
      navigate('/login', { replace: true });
    },
  });
}
