import { EmptyState, ErrorState, LoadingState } from '@fanout/ui/components/state';
import { useQuery } from '@tanstack/react-query';
import { Compass } from 'lucide-react';
import { lazy, Suspense } from 'react';
import { api, ApiError, keys } from './api';
import { MeProvider } from './auth';
import { TouchButton } from './components/common';
import { Shell } from './components/Shell';
import { LoginScreen } from './screens/LoginScreen';
import { QueueScreen } from './screens/QueueScreen';
import { navigate, useLocation } from './router';

const PostScreen = lazy(() => import('./screens/PostScreen').then((m) => ({ default: m.PostScreen })));
const ProposalScreen = lazy(() => import('./screens/ProposalScreen').then((m) => ({ default: m.ProposalScreen })));
const BrowseScreen = lazy(() => import('./screens/BrowseScreen').then((m) => ({ default: m.BrowseScreen })));
const WeekScreen = lazy(() => import('./screens/WeekScreen').then((m) => ({ default: m.WeekScreen })));

export function App() {
  const { pathname } = useLocation();
  if (pathname === '/login') return <LoginScreen />;
  return <AuthenticatedApp pathname={pathname} />;
}

function Screen({ pathname }: { pathname: string }) {
  const post = /^\/post\/([^/]+)$/.exec(pathname);
  if (post?.[1]) return <PostScreen id={decodeURIComponent(post[1])} />;
  const proposal = /^\/vorschlag\/([^/]+)$/.exec(pathname);
  if (proposal?.[1]) return <ProposalScreen id={decodeURIComponent(proposal[1])} />;
  if (pathname === '/') return <QueueScreen />;
  if (pathname === '/entwuerfe') return <BrowseScreen />;
  if (pathname === '/woche') return <WeekScreen />;
  return (
    <EmptyState
      icon={<Compass />}
      title="Seite nicht gefunden"
      className="pt-24"
      action={
        <TouchButton variant="primary" onClick={() => navigate('/')}>
          Zu den Freigaben
        </TouchButton>
      }
    />
  );
}

function AuthenticatedApp({ pathname }: { pathname: string }) {
  const me = useQuery({ queryKey: keys.me, queryFn: api.me, staleTime: 60_000 });

  if (me.isPending) return <LoadingState className="min-h-dvh" />;
  if (me.isError) {
    // 401 already redirected to the login screen.
    if (me.error instanceof ApiError && me.error.status === 401) return <LoadingState className="min-h-dvh" />;
    return <ErrorState error={me.error} onRetry={() => void me.refetch()} className="min-h-dvh justify-center" />;
  }

  return (
    <MeProvider me={me.data}>
      <Shell nav={!/^\/(post|vorschlag)\//.test(pathname)}>
        <Suspense fallback={<LoadingState className="pt-24" />}>
          <Screen pathname={pathname} />
        </Suspense>
      </Shell>
    </MeProvider>
  );
}
