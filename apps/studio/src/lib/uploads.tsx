import { listen } from '@tauri-apps/api/event';
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { errorMessage, files, HubError, type UploadKind } from './hub';
import { fileName } from './media';

export type UploadStatus = 'queued' | 'uploading' | 'done' | 'error' | 'canceled';

/**
 * What happened after the bytes arrived (e.g. "Entwurf angelegt", or a failed draft with a retry). Without it
 * a finished upload just shows its size.
 */
export type UploadFollowUp = {
  state: 'pending' | 'done' | 'error';
  text: string;
  action?: { label: string; run: () => void };
};

export type UploadItem = {
  id: string;
  kind: UploadKind;
  path: string;
  name: string;
  /** Free text shown under the progress bar ("Entwurf wird angelegt", "Ordner: Musik"). */
  note?: string;
  followUp?: UploadFollowUp;
  total: number;
  sent: number;
  status: UploadStatus;
  error?: string;
  startedAt?: number;
  finishedAt?: number;
};

type StartOptions = {
  kind: UploadKind;
  path: string;
  query: Record<string, string>;
  note?: string;
  /** Own id for the queue entry, so the caller can attach a follow-up later. */
  id?: string;
};

type UploadsApi = {
  items: UploadItem[];
  /** Uploads a file and resolves with the Hub's JSON response (Media or Asset). */
  start: <T>(options: StartOptions) => Promise<T>;
  cancel: (id: string) => void;
  /** Sets or clears the follow-up of a queue entry. */
  setFollowUp: (id: string, followUp: UploadFollowUp | undefined) => void;
  clearFinished: () => void;
};

const UploadsContext = createContext<UploadsApi | null>(null);
const MAX_PARALLEL = 2;

export function UploadsProvider({ children }: { children: ReactNode }) {
  const [items, setItems] = useState<UploadItem[]>([]);
  const running = useRef(0);
  const waiting = useRef<(() => void)[]>([]);
  const canceled = useRef(new Set<string>());

  const patch = useCallback((id: string, update: Partial<UploadItem>) => {
    setItems((list) => list.map((item) => (item.id === id ? { ...item, ...update } : item)));
  }, []);

  useEffect(() => {
    const unlisten = listen<{ upload_id: string; sent: number; total: number }>('upload-progress', ({ payload }) => {
      setItems((list) =>
        list.map((item) => (item.id === payload.upload_id && item.status === 'uploading' ? { ...item, sent: payload.sent, total: payload.total } : item)),
      );
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, []);

  const acquire = useCallback(async () => {
    if (running.current < MAX_PARALLEL) {
      running.current += 1;
      return;
    }
    await new Promise<void>((resolve) => waiting.current.push(resolve));
    running.current += 1;
  }, []);

  const release = useCallback(() => {
    running.current -= 1;
    waiting.current.shift()?.();
  }, []);

  const start = useCallback(
    async <T,>({ kind, path, query, note, id = crypto.randomUUID() }: StartOptions): Promise<T> => {
      const total = await files.size(path).catch(() => 0);
      setItems((list) => [{ id, kind, path, name: query.filename || fileName(path), note, total, sent: 0, status: 'queued' as const }, ...list].slice(0, 50));
      await acquire();
      if (canceled.current.has(id)) {
        release();
        throw new HubError(0, 'canceled', 'Upload abgebrochen.');
      }
      patch(id, { status: 'uploading', startedAt: Date.now() });
      try {
        const result = await files.upload<T>(id, kind, path, query);
        patch(id, { status: 'done', sent: total, finishedAt: Date.now() });
        return result;
      } catch (err) {
        const isCanceled = err instanceof HubError && err.code === 'canceled';
        patch(id, { status: isCanceled ? 'canceled' : 'error', error: errorMessage(err), finishedAt: Date.now() });
        throw err;
      } finally {
        release();
      }
    },
    [acquire, patch, release],
  );

  const cancel = useCallback(
    (id: string) => {
      canceled.current.add(id);
      setItems((list) => list.map((item) => (item.id === id && item.status === 'queued' ? { ...item, status: 'canceled' } : item)));
      void files.cancelUpload(id);
    },
    [],
  );

  const setFollowUp = useCallback((id: string, followUp: UploadFollowUp | undefined) => patch(id, { followUp }), [patch]);

  // Entries whose follow-up is still running or offers a retry stay; everything else finished is removed.
  const clearFinished = useCallback(
    () => setItems((list) => list.filter((i) => i.status === 'queued' || i.status === 'uploading' || i.followUp?.state === 'pending' || i.followUp?.state === 'error')),
    [],
  );

  const api = useMemo(() => ({ items, start, cancel, setFollowUp, clearFinished }), [items, start, cancel, setFollowUp, clearFinished]);
  return <UploadsContext.Provider value={api}>{children}</UploadsContext.Provider>;
}

export function useUploads(): UploadsApi {
  const ctx = useContext(UploadsContext);
  if (!ctx) throw new Error('useUploads outside UploadsProvider');
  return ctx;
}

/** Bytes per second since the upload started. */
export function uploadSpeed(item: UploadItem, now = Date.now()): number | null {
  if (!item.startedAt || item.sent === 0) return null;
  const seconds = ((item.finishedAt ?? now) - item.startedAt) / 1000;
  return seconds > 0.5 ? item.sent / seconds : null;
}
