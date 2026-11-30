import { Button } from '@fanout/ui/components/button';
import { EmptyState, ErrorState, LoadingState } from '@fanout/ui/components/state';
import { useQuery } from '@tanstack/react-query';
import { Compass, Lock } from 'lucide-react';
import { type ComponentType, lazy, Suspense, useEffect } from 'react';
import { api, ApiError, keys, type Me } from './api';
import { hasPermission, MeProvider, PERM } from './auth';
import { AppShell, NAV, Page } from './components/AppShell';
import { PermissionName } from './components/common';
import { LoginPage } from './pages/LoginPage';
import { NoAccessPage } from './pages/NoAccessPage';
import { Link, navigate, useLocation } from './router';

// Pages are split into their own chunks; the shell and login load first.
const UsersPage = lazy(() => import('./pages/UsersPage').then((m) => ({ default: m.UsersPage })));
const GroupsPage = lazy(() => import('./pages/GroupsPage').then((m) => ({ default: m.GroupsPage })));
const RolesPage = lazy(() => import('./pages/RolesPage').then((m) => ({ default: m.RolesPage })));
const ChannelsPage = lazy(() => import('./pages/ChannelsPage').then((m) => ({ default: m.ChannelsPage })));
const SystemPage = lazy(() => import('./pages/SystemPage').then((m) => ({ default: m.SystemPage })));
const IntegrationsPage = lazy(() => import('./pages/IntegrationsPage').then((m) => ({ default: m.IntegrationsPage })));
const AuditPage = lazy(() => import('./pages/AuditPage').then((m) => ({ default: m.AuditPage })));

/** Page titles are the navigation labels. */
const ROUTES: Record<string, { component: ComponentType; permission: string; title: string }> = {
  '/users': { component: UsersPage, permission: PERM.userManage, title: 'Benutzer' },
  '/groups': { component: GroupsPage, permission: PERM.userManage, title: 'Gruppen' },
  '/roles': { component: RolesPage, permission: PERM.adminAccess, title: 'Rollen & Rechte' },
  '/channels': { component: ChannelsPage, permission: PERM.adminAccess, title: 'Kanäle' },
  '/integrations': { component: IntegrationsPage, permission: PERM.integrationManage, title: 'Integrationen' },
  '/system': { component: SystemPage, permission: PERM.auditView, title: 'System & Jobs' },
  '/audit': { component: AuditPage, permission: PERM.auditView, title: 'Audit-Log' },
};

/** First page in nav order the user may open. */
export function homePath(me: Me): string {
  for (const section of NAV) {
    for (const item of section.items) if (hasPermission(me, item.permission)) return item.to;
  }
  return '/channels';
}

export function App() {
  const { pathname } = useLocation();
  if (pathname === '/login') return <LoginPage />;
  return <AuthenticatedApp pathname={pathname} />;
}

function AuthenticatedApp({ pathname }: { pathname: string }) {
  const me = useQuery({ queryKey: keys.me, queryFn: api.me, staleTime: 60_000 });

  const route = ROUTES[pathname];
  const title = route?.title;
  useEffect(() => {
    if (title) document.title = `${title} · Fanout Hub`;
  }, [title]);

  const isHome = pathname === '/';
  const data = me.data;
  useEffect(() => {
    if (isHome && data && hasPermission(data, PERM.adminAccess)) navigate(homePath(data), { replace: true });
  }, [isHome, data]);

  if (me.isPending) return <LoadingState className="h-full" label="Sitzung wird geprüft…" />;
  if (me.isError) {
    // 401 is handled globally (redirect to /login); everything else gets a retry.
    if (me.error instanceof ApiError && me.error.status === 401) return <LoadingState className="h-full" label="Weiterleitung zur Anmeldung…" />;
    return <ErrorState className="h-full justify-center" error={me.error} onRetry={() => void me.refetch()} />;
  }

  if (!hasPermission(me.data, PERM.adminAccess)) return <NoAccessPage me={me.data} />;

  let content;
  if (isHome) content = <LoadingState />;
  else if (!route) content = <NotFound home={homePath(me.data)} />;
  else if (!hasPermission(me.data, route.permission)) content = <Forbidden permission={route.permission} home={homePath(me.data)} />;
  else {
    const Component = route.component;
    content = (
      <Suspense fallback={<LoadingState />}>
        <Component />
      </Suspense>
    );
  }

  return (
    <MeProvider me={me.data}>
      <AppShell pathname={pathname}>{content}</AppShell>
    </MeProvider>
  );
}

function NotFound({ home }: { home: string }) {
  return (
    <Page>
      <EmptyState
        icon={<Compass />}
        title="Seite nicht gefunden"
        description="Diese Adresse gibt es im Hub nicht."
        action={
          <Button variant="primary" onClick={() => navigate(home)}>
            Zur Übersicht
          </Button>
        }
      />
    </Page>
  );
}

function Forbidden({ permission, home }: { permission: string; home: string }) {
  return (
    <Page>
      <EmptyState
        icon={<Lock />}
        title="Kein Zugriff auf diesen Bereich"
        description={
          <>
            Dafür fehlt dir das Recht <PermissionName permission={permission} />. Wende dich an eine Administratorin oder einen Administrator.
          </>
        }
        action={
          <Link to={home} className="text-primary hover:underline">
            Zur Übersicht
          </Link>
        }
      />
    </Page>
  );
}
