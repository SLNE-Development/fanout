import { Button } from '@fanout/ui/components/button';
import { ConfirmProvider } from '@fanout/ui/components/confirm';
import { LoadingState } from '@fanout/ui/components/state';
import { ToastProvider } from '@fanout/ui/components/toast';
import { confirmLeave, NavigationGuardProvider } from '@fanout/ui/navigation-guard';
import { BrandMark } from '@fanout/ui/components/misc';
import { QueryClientProvider, useQuery } from '@tanstack/react-query';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { CloudOff, LogOut, RefreshCw } from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { ErrorBoundary } from './components/ErrorBoundary';
import { Shell } from './components/Shell';
import { UpdateBanner } from './components/UpdateBanner';
import { errorMessage, onUnauthenticated, session, type Me } from './lib/hub';
import { queryClient } from './lib/query';
import { RouterProvider, useRouter } from './lib/router';
import { SessionProvider, type SessionValue } from './lib/session';
import { useSignOut } from './lib/signOut';
import { UpdaterProvider } from './lib/updater';
import { UploadsProvider } from './lib/uploads';
import { Analytics } from './screens/Analytics';
import { Assets } from './screens/Assets';
import { Calendar } from './screens/Calendar';
import { Composer } from './screens/composer/Composer';
import { MakeVideo } from './screens/makeVideo/MakeVideo';
import { Library } from './screens/Library';
import { Proposals } from './screens/Proposals';
import { Login } from './screens/Login';
import { Settings } from './screens/Settings';
import { VideoAnalytics } from './screens/VideoAnalytics';
import { Inbox } from './screens/Inbox';
import { Series } from './screens/Series';
import { Tasks } from './screens/Tasks';
import { Trends } from './screens/Trends';

type Phase =
  | { kind: 'loading' }
  | { kind: 'login' }
  | { kind: 'unreachable'; message: string }
  | { kind: 'ready'; hubUrl: string; me: Me };

export function App() {
  return (
    <QueryClientProvider client={queryClient}>
      {/* Bottom-center: the right dock keeps its action buttons in its lower corner, and the main area stays clear
          at the bottom (Main has extra bottom padding), so toasts never sit on top of a button. */}
      <ToastProvider placement="bottom-center">
        <ConfirmProvider>
          <NavigationGuardProvider>
            <UpdaterProvider>
              <Root />
              <UpdateBanner />
            </UpdaterProvider>
          </NavigationGuardProvider>
        </ConfirmProvider>
      </ToastProvider>
    </QueryClientProvider>
  );
}

function Root() {
  const [phase, setPhase] = useState<Phase>({ kind: 'loading' });

  const restore = useCallback(async () => {
    setPhase({ kind: 'loading' });
    try {
      const current = await session.current();
      setPhase(current ? { kind: 'ready', hubUrl: current.hub_url, me: current.me } : { kind: 'login' });
    } catch (err) {
      setPhase({ kind: 'unreachable', message: errorMessage(err) });
    }
  }, []);

  useEffect(() => {
    void restore();
  }, [restore]);

  useEffect(() => {
    onUnauthenticated(() => {
      queryClient.clear();
      setPhase({ kind: 'login' });
    });
    return () => onUnauthenticated(null);
  }, []);

  const logout = useCallback(async () => {
    try {
      await session.logout();
    } finally {
      queryClient.clear();
      setPhase({ kind: 'login' });
    }
  }, []);
  const { signOut } = useSignOut(logout);

  if (phase.kind === 'loading') {
    return (
      <div className="grid h-screen place-items-center bg-canvas">
        <div className="flex flex-col items-center gap-3">
          <BrandMark size={48} />
          <LoadingState label="Verbinde mit dem Hub…" className="py-2" />
        </div>
      </div>
    );
  }

  if (phase.kind === 'login') {
    return <Login onLoggedIn={(hubUrl, me) => setPhase({ kind: 'ready', hubUrl, me })} />;
  }

  if (phase.kind === 'unreachable') {
    return (
      <div className="grid h-screen place-items-center bg-canvas p-6">
        <div role="alert" className="flex max-w-md flex-col items-center gap-3 rounded-md border border-line bg-surface p-6 text-center">
          <CloudOff aria-hidden="true" className="size-8 text-danger" />
          <h1 className="m-0 text-title font-semibold">Hub nicht erreichbar</h1>
          <p className="m-0 text-xs text-muted">{phase.message}</p>
          <div className="mt-1 flex gap-2">
            <Button variant="primary" onClick={() => void restore()}>
              <RefreshCw />
              Erneut versuchen
            </Button>
            <Button variant="danger" onClick={() => void signOut()}>
              <LogOut />
              Abmelden
            </Button>
          </div>
        </div>
      </div>
    );
  }

  return <Workspace hubUrl={phase.hubUrl} initialMe={phase.me} logout={logout} onLoggedOut={() => setPhase({ kind: 'login' })} />;
}

function Workspace({ hubUrl, initialMe, logout, onLoggedOut }: { hubUrl: string; initialMe: Me; logout: () => Promise<void>; onLoggedOut: () => void }) {
  // Re-check the session periodically: keeps permissions fresh and drives the online indicator.
  const meQuery = useQuery({
    queryKey: ['session'],
    queryFn: () => session.current(),
    refetchInterval: 60_000,
    initialData: { hub_url: hubUrl, me: initialMe },
    initialDataUpdatedAt: Date.now(),
    staleTime: 30_000,
    retry: false,
  });

  useEffect(() => {
    if (meQuery.data === null) onLoggedOut();
  }, [meQuery.data, onLoggedOut]);

  const value = useMemo<SessionValue>(
    () => ({ hubUrl, me: meQuery.data?.me ?? initialMe, online: !meQuery.isError, logout }),
    [hubUrl, initialMe, logout, meQuery.data, meQuery.isError],
  );

  return (
    <SessionProvider value={value}>
      <UploadsProvider>
        <RouterProvider>
          <CloseGuard />
          <Shell>
            <ScreenBoundary />
          </Shell>
        </RouterProvider>
      </UploadsProvider>
    </SessionProvider>
  );
}

/** Asks before the window closes while the composer holds unsaved changes. */
function CloseGuard() {
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    const win = getCurrentWindow();
    win
      .onCloseRequested(async (event) => {
        event.preventDefault();
        if (await confirmLeave()) await win.destroy();
      })
      .then((fn) => (disposed ? fn() : (unlisten = fn)))
      .catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);
  return null;
}

function ScreenBoundary() {
  const { route, navigate } = useRouter();
  const key = route.name + ('postId' in route ? route.postId : '');
  return (
    <ErrorBoundary
      key={key}
      onReset={() => void navigate({ name: 'library' }, { force: true })}
    >
      <Screen />
    </ErrorBoundary>
  );
}

function Screen() {
  const { route } = useRouter();
  switch (route.name) {
    case 'library':
      return <Library />;
    case 'composer':
      return <Composer key={route.postId} postId={route.postId} />;
    case 'calendar':
      return <Calendar />;
    case 'analytics':
      return <Analytics />;
    case 'video-analytics':
      return <VideoAnalytics key={route.postId} postId={route.postId} />;
    case 'assets':
      return <Assets />;
    case 'proposals':
      return <Proposals />;
    case 'make-video':
      return <MakeVideo />;
    case 'series':
      return <Series />;
    case 'inbox':
      return <Inbox key={route.postId ?? ''} />;
    case 'trends':
      return <Trends />;
    case 'tasks':
      return <Tasks />;
    case 'settings':
      return <Settings section={route.section ?? 'account'} create={route.create} />;
  }
}
