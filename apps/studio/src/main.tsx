import { setErrorFormatter } from '@fanout/ui/errors';
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { errorMessage } from './lib/hub';
import { applyTheme, storedTheme } from './lib/theme';
import './index.css';

applyTheme(storedTheme());
// Shared toasts, error states and confirm dialogs show Hub errors in the same German wording as the screens.
setErrorFormatter(errorMessage);

// A desktop app, not a web page: no browser context menu (Reload, Inspect, …). Copy and paste stay on Ctrl+C/V.
document.addEventListener('contextmenu', (event) => event.preventDefault());

const root = document.getElementById('root');
if (!root) throw new Error('#root fehlt');
createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
