import { ConfirmProvider } from '@fanout/ui/components/confirm';
import { ToastProvider } from '@fanout/ui/components/toast';
import { setErrorFormatter } from '@fanout/ui/errors';
import { NavigationGuardProvider } from '@fanout/ui/navigation-guard';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { ApiError, errorMessage, onUnauthorized } from './api';
import { App } from './App';
import { navigate } from './router';
import './index.css';

setErrorFormatter(errorMessage);

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 15_000,
      // Only retry transient failures (network, 5xx); 4xx answers are final.
      retry: (failureCount, error) =>
        error instanceof ApiError && (error.status === 0 || error.status >= 500) ? failureCount < 2 : false,
    },
  },
});

onUnauthorized(() => {
  if (window.location.pathname === '/login') return;
  queryClient.clear();
  const here = window.location.pathname + window.location.search;
  navigate(here === '/' ? '/login' : `/login?next=${encodeURIComponent(here)}`, { replace: true, force: true });
});

const root = document.getElementById('root');
if (!root) throw new Error('#root missing');

createRoot(root).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <ToastProvider>
        <ConfirmProvider>
          <NavigationGuardProvider>
            <App />
          </NavigationGuardProvider>
        </ConfirmProvider>
      </ToastProvider>
    </QueryClientProvider>
  </StrictMode>,
);
