import { Button } from '@fanout/ui/components/button';
import { CircleAlert, Download, LoaderCircle, X } from 'lucide-react';
import { formatBytes } from '../lib/format';
import { useUpdater } from '../lib/updater';

/** Unobtrusive bottom-left card announcing a new release, with download progress. */
export function UpdateBanner() {
  const { status, bannerOpen, install, later } = useUpdater();
  if (!bannerOpen) return null;

  const busy = status.kind === 'downloading' || status.kind === 'installing';
  const percent =
    status.kind === 'downloading' && status.total ? Math.min(100, Math.round((status.downloaded / status.total) * 100)) : status.kind === 'installing' ? 100 : null;

  return (
    <div
      role="status"
      aria-live="polite"
      className="fixed bottom-4 left-[58px] z-[55] flex w-[340px] flex-col gap-2.5 rounded-md border border-line bg-surface px-3 py-2.5 shadow-overlay"
    >
      <div className="flex items-start gap-2.5">
        {status.kind === 'error' ? (
          <CircleAlert aria-hidden="true" className="mt-0.5 size-4 shrink-0 text-danger" />
        ) : busy ? (
          <LoaderCircle aria-hidden="true" className="mt-0.5 size-4 shrink-0 animate-spin text-primary" />
        ) : (
          <Download aria-hidden="true" className="mt-0.5 size-4 shrink-0 text-primary" />
        )}
        <div className="min-w-0 flex-1">
          {status.kind === 'available' && (
            <>
              <p className="text-[12.5px] font-semibold">Version {status.version} ist verfügbar</p>
              {status.notes && <p className="mt-0.5 line-clamp-3 text-xs break-words text-muted">{status.notes}</p>}
            </>
          )}
          {status.kind === 'downloading' && (
            <>
              <p className="text-[12.5px] font-semibold">Version {status.version} wird geladen…</p>
              <p className="mt-0.5 text-xs text-muted tabular-nums">
                {formatBytes(status.downloaded)}
                {status.total ? ` von ${formatBytes(status.total)} · ${percent} %` : ''}
              </p>
            </>
          )}
          {status.kind === 'installing' && (
            <>
              <p className="text-[12.5px] font-semibold">Version {status.version} wird installiert…</p>
              <p className="mt-0.5 text-xs text-muted">Fanout Studio startet gleich neu.</p>
            </>
          )}
          {status.kind === 'error' && (
            <>
              <p className="text-[12.5px] font-semibold">Update fehlgeschlagen</p>
              <p className="mt-0.5 text-xs break-words text-muted">{status.message}</p>
            </>
          )}
        </div>
        {!busy && (
          <button
            type="button"
            aria-label="Update-Hinweis schließen"
            onClick={later}
            className="grid size-5 cursor-pointer place-items-center rounded-sm text-muted hover:bg-surface-raised"
          >
            <X className="size-3.5" />
          </button>
        )}
      </div>
      {busy && (
        <div
          role="progressbar"
          aria-label="Download-Fortschritt"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={percent ?? undefined}
          className="h-1 overflow-hidden rounded-full bg-surface-sunken"
        >
          <div className={percent === null ? 'h-full w-1/3 animate-pulse bg-primary' : 'h-full bg-primary transition-[width]'} style={percent === null ? undefined : { width: `${percent}%` }} />
        </div>
      )}
      {(status.kind === 'available' || status.kind === 'error') && (
        <div className="flex justify-end gap-2">
          <Button size="sm" onClick={later}>
            Später
          </Button>
          <Button size="sm" variant="primary" onClick={() => void install()}>
            {status.kind === 'error' ? 'Erneut versuchen' : 'Jetzt aktualisieren'}
          </Button>
        </div>
      )}
    </div>
  );
}
