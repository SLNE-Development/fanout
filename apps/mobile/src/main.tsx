import { ConfirmProvider } from '@fanout/ui/components/confirm';
import { ToastProvider } from '@fanout/ui/components/toast';
import { setErrorFormatter } from '@fanout/ui/errors';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { ApiError, errorMessage, onUnauthorized } from './api';
import { App } from './App';
import { registerServiceWorker } from './pwa';
import { navigate } from './router';
import { followSystemTheme } from './theme';
import './index.css';

followSystemTheme();
setErrorFormatter(errorMessage);
registerServiceWorker();

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 15_000,
      refetchOnWindowFocus: true,
      retry: (failureCount, error) =>
        error instanceof ApiError && (error.status === 0 || error.status >= 500) ? failureCount < 2 : false,
    },
  },
});

onUnauthorized(() => {
  if (window.location.pathname === '/m/login') return;
  queryClient.clear();
  const here = window.location.pathname.replace(/^\/m/, '') + window.location.search;
  navigate(here === '/' || here === '' ? '/login' : `/login?next=${encodeURIComponent(here)}`, { replace: true });
});

const root = document.getElementById('root');
if (!root) throw new Error('#root missing');

createRoot(root).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      {/* Above the bottom navigation / action bar and the home indicator. */}
      <ToastProvider placement="bottom-center" offset={100}>
        <ConfirmProvider>
          <App />
        </ConfirmProvider>
      </ToastProvider>
    </QueryClientProvider>
  </StrictMode>,
);
