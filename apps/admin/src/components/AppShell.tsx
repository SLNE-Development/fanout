import { Badge } from '@fanout/ui/components/badge';
import { BrandMark } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { useQuery } from '@tanstack/react-query';
import { Activity, BookText, LayoutGrid, Link2, LogOut, type LucideIcon, ShieldCheck, Users } from 'lucide-react';
import type { ReactNode } from 'react';
import { api, keys } from '../api';
import { PERM, useCan, useCurrentUser, useLogout } from '../auth';
import { Link } from '../router';
import { Avatar } from './common';
import { Menu, MenuHeader, MenuItem } from './menu';

export type NavItem = { to: string; label: string; icon: LucideIcon; permission: string };

export const NAV: { section: string; items: NavItem[] }[] = [
  {
    section: 'Verwaltung',
    items: [
      { to: '/users', label: 'Benutzer', icon: Users, permission: PERM.userManage },
      { to: '/groups', label: 'Gruppen', icon: LayoutGrid, permission: PERM.userManage },
      { to: '/roles', label: 'Rollen & Rechte', icon: ShieldCheck, permission: PERM.adminAccess },
    ],
  },
  {
    section: 'Plattformen',
    items: [{ to: '/channels', label: 'Kanäle', icon: Link2, permission: PERM.adminAccess }],
  },
  {
    section: 'Betrieb',
    items: [
      { to: '/system', label: 'System & Jobs', icon: Activity, permission: PERM.auditView },
      { to: '/audit', label: 'Audit-Log', icon: BookText, permission: PERM.auditView },
    ],
  },
];

function useNavCounts(): Record<string, number | undefined> {
  const can = useCan();
  const users = useQuery({ queryKey: keys.users, queryFn: api.users, enabled: can(PERM.userManage) });
  const groups = useQuery({ queryKey: keys.groups, queryFn: api.groups, enabled: can(PERM.userManage) });
  const roles = useQuery({ queryKey: keys.roles, queryFn: api.roles });
  const channels = useQuery({ queryKey: keys.channels, queryFn: api.channels });
  return {
    '/users': users.data?.length,
    '/groups': groups.data?.length,
    '/roles': roles.data?.length,
    '/channels': channels.data?.length,
  };
}

function HealthIndicator() {
  const health = useQuery({ queryKey: keys.health, queryFn: api.health, refetchInterval: 30_000, retry: false });
  const ok = health.isSuccess && health.data?.status === 'ok';
  const label = health.isPending ? 'Status wird geprüft…' : ok ? 'Hub erreichbar' : 'Hub nicht erreichbar';
  return (
    <span className="hidden items-center gap-1.5 text-xs sm:flex" role="status">
      <span
        aria-hidden="true"
        className={cn('size-[7px] rounded-full', health.isPending ? 'bg-muted' : ok ? 'bg-success' : 'bg-danger')}
      />
      {label}
    </span>
  );
}

function UserMenu() {
  const me = useCurrentUser();
  const logout = useLogout();
  return (
    <Menu
      triggerLabel={`Konto von ${me.name}`}
      triggerClassName="cursor-pointer rounded-full"
      trigger={<Avatar name={me.name} />}
    >
      <MenuHeader>
        <div className="font-semibold">{me.name}</div>
        <div className="text-xs text-muted">{me.email}</div>
      </MenuHeader>
      <MenuItem onClick={() => logout.mutate()} disabled={logout.isPending}>
        <LogOut aria-hidden="true" />
        Abmelden
      </MenuItem>
    </Menu>
  );
}

export function AppShell({ pathname, children }: { pathname: string; children: ReactNode }) {
  const can = useCan();
  const counts = useNavCounts();
  const logout = useLogout();

  return (
    <div className="grid h-full grid-rows-[40px_minmax(0,1fr)] bg-canvas">
      <header className="flex min-w-0 items-center gap-2.5 border-b border-line bg-surface px-2.5">
        <Link to="/" className="flex items-center gap-2.5 rounded-sm text-text no-underline">
          <BrandMark hub size={24} />
          <span className="font-brand text-[15px] font-bold">Fanout Hub</span>
        </Link>
        <Badge tone="muted">Admin</Badge>
        <span aria-hidden="true" className="h-[18px] w-px bg-line" />
        <span className="truncate font-mono text-xs text-muted">{window.location.host}</span>
        <div className="flex-1" />
        <HealthIndicator />
        <span aria-hidden="true" className="hidden h-[18px] w-px bg-line sm:block" />
        <UserMenu />
      </header>

      <div className="flex min-h-0 min-w-0">
        <nav aria-label="Hub-Navigation" className="flex w-[220px] shrink-0 flex-col border-r border-line bg-surface">
          {NAV.map((section) => {
            const items = section.items.filter((item) => can(item.permission));
            if (items.length === 0) return null;
            return (
              <div key={section.section}>
                <div className="px-3 pt-3.5 pb-1.5 text-[11px] font-semibold tracking-[0.04em] text-muted uppercase">{section.section}</div>
                <ul className="flex flex-col gap-0.5 px-2">
                  {items.map((item) => {
                    const active = pathname === item.to || pathname.startsWith(`${item.to}/`);
                    const Icon = item.icon;
                    const count = counts[item.to];
                    return (
                      <li key={item.to}>
                        <Link
                          to={item.to}
                          aria-current={active ? 'page' : undefined}
                          className={cn(
                            'flex h-[30px] items-center gap-[9px] rounded-sm px-2.5 text-[13px] text-muted no-underline hover:bg-surface-raised hover:text-text',
                            active && 'bg-surface-raised font-semibold text-text shadow-[inset_2px_0_0_var(--accent)]',
                          )}
                        >
                          <Icon aria-hidden="true" className="size-4 shrink-0" strokeWidth={1.8} />
                          {item.label}
                          {count !== undefined && <span className="ml-auto font-mono text-[11.5px] font-normal text-muted">{count}</span>}
                        </Link>
                      </li>
                    );
                  })}
                </ul>
              </div>
            );
          })}
          <div className="flex-1" />
          <div className="border-t border-line px-2 py-2.5">
            <button
              type="button"
              onClick={() => logout.mutate()}
              disabled={logout.isPending}
              className="flex h-[30px] w-full cursor-pointer items-center gap-[9px] rounded-sm px-2.5 text-[13px] text-muted hover:bg-surface-raised hover:text-text"
            >
              <LogOut aria-hidden="true" className="size-4" strokeWidth={1.8} />
              Abmelden
            </button>
          </div>
        </nav>

        <main id="main" className="min-w-0 flex-1 overflow-auto">
          {children}
        </main>
      </div>
    </div>
  );
}

/** Standard page padding of the workbench main area. */
export function Page({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn('flex flex-col gap-4 px-7 pt-[22px] pb-10', className)}>{children}</div>;
}
