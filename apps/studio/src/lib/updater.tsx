import { getVersion } from '@tauri-apps/api/app';
import { relaunch } from '@tauri-apps/plugin-process';
import { check, type Update } from '@tauri-apps/plugin-updater';
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

/** How often the app looks for a new release while it is running. */
const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;

export type UpdateStatus =
  | { kind: 'idle' }
  | { kind: 'checking' }
  | { kind: 'up-to-date'; checkedAt: Date }
  | { kind: 'available'; version: string; notes: string | null; date: string | null }
  | { kind: 'downloading'; version: string; downloaded: number; total: number | null }
  | { kind: 'installing'; version: string }
  | { kind: 'error'; message: string };

type UpdaterApi = {
  /** Version of the running app (from the bundle). */
  currentVersion: string | null;
  status: UpdateStatus;
  /** True while the banner should be visible (an update exists and was not put off). */
  bannerOpen: boolean;
  /** Looks for an update. `manual` checks always re-open the banner and report errors. */
  checkNow: (manual?: boolean) => Promise<void>;
  /** Downloads, installs and restarts. */
  install: () => Promise<void>;
  /** Hides the banner until a later check (or a manual one). */
  later: () => void;
};

const UpdaterContext = createContext<UpdaterApi | null>(null);

function messageOf(err: unknown): string {
  if (err instanceof Error) return err.message;
  if (typeof err === 'string') return err;
  return 'Unbekannter Fehler';
}

/** Turns markdown release notes into a short plain-text summary. */
export function summarizeNotes(body: string | null | undefined, max = 220): string | null {
  if (!body) return null;
  const text = body
    .replace(/<!--[\s\S]*?-->/g, '')
    .split(/\r?\n/)
    .map((line) =>
      line
        .replace(/^#{1,6}\s+/, '')
        .replace(/^\s*[-*+]\s+/, '• ')
        .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
        .replace(/[*_`]/g, '')
        .trim(),
    )
    .filter(Boolean)
    .join(' ');
  if (!text) return null;
  return text.length > max ? `${text.slice(0, max - 1).trimEnd()}…` : text;
}

export function UpdaterProvider({ children }: { children: ReactNode }) {
  const [currentVersion, setCurrentVersion] = useState<string | null>(null);
  const [status, setStatus] = useState<UpdateStatus>({ kind: 'idle' });
  const [dismissed, setDismissed] = useState<string | null>(null);
  const update = useRef<Update | null>(null);
  const busy = useRef(false);

  useEffect(() => {
    getVersion()
      .then(setCurrentVersion)
      .catch((err: unknown) => console.warn('[updater] Version nicht lesbar:', err));
  }, []);

  const checkNow = useCallback(async (manual = false) => {
    if (busy.current) return;
    busy.current = true;
    if (manual) setStatus({ kind: 'checking' });
    try {
      const found = await check();
      const previous = update.current;
      update.current = found;
      if (previous && previous !== found) void previous.close().catch(() => undefined);
      if (found) {
        setStatus({ kind: 'available', version: found.version, notes: summarizeNotes(found.body), date: found.date ?? null });
        if (manual) setDismissed(null);
      } else {
        setStatus({ kind: 'up-to-date', checkedAt: new Date() });
      }
    } catch (err) {
      // No release yet, offline, `tauri dev` without updater artifacts … — never disturb the user for that.
      console.warn('[updater] Suche nach Updates fehlgeschlagen:', err);
      setStatus(manual ? { kind: 'error', message: messageOf(err) } : { kind: 'idle' });
    } finally {
      busy.current = false;
    }
  }, []);

  useEffect(() => {
    const first = setTimeout(() => void checkNow(), 5_000);
    const timer = setInterval(() => void checkNow(), CHECK_INTERVAL_MS);
    return () => {
      clearTimeout(first);
      clearInterval(timer);
    };
  }, [checkNow]);

  const install = useCallback(async () => {
    const found = update.current;
    if (!found || busy.current) return;
    busy.current = true;
    const version = found.version;
    let downloaded = 0;
    let total: number | null = null;
    setStatus({ kind: 'downloading', version, downloaded, total });
    try {
      await found.downloadAndInstall((event) => {
        if (event.event === 'Started') {
          total = event.data.contentLength ?? null;
          setStatus({ kind: 'downloading', version, downloaded, total });
        } else if (event.event === 'Progress') {
          downloaded += event.data.chunkLength;
          setStatus({ kind: 'downloading', version, downloaded, total });
        } else if (event.event === 'Finished') {
          setStatus({ kind: 'installing', version });
        }
      });
      setStatus({ kind: 'installing', version });
      // On Windows the installer has already closed the app at this point.
      await relaunch();
    } catch (err) {
      console.warn('[updater] Installation fehlgeschlagen:', err);
      setStatus({ kind: 'error', message: messageOf(err) });
    } finally {
      busy.current = false;
    }
  }, []);

  const later = useCallback(() => {
    if (status.kind === 'available') setDismissed(status.version);
    if (status.kind === 'error') setStatus({ kind: 'idle' });
  }, [status]);

  const bannerOpen =
    (status.kind === 'available' && dismissed !== status.version) ||
    status.kind === 'downloading' ||
    status.kind === 'installing' ||
    (status.kind === 'error' && update.current !== null && dismissed !== update.current.version);

  const api = useMemo<UpdaterApi>(
    () => ({ currentVersion, status, bannerOpen, checkNow, install, later }),
    [bannerOpen, checkNow, currentVersion, install, later, status],
  );

  return <UpdaterContext.Provider value={api}>{children}</UpdaterContext.Provider>;
}

export function useUpdater(): UpdaterApi {
  const ctx = useContext(UpdaterContext);
  if (!ctx) throw new Error('useUpdater outside UpdaterProvider');
  return ctx;
}
