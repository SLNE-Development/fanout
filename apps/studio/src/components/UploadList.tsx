import { Button } from '@fanout/ui/components/button';
import { Progress } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { CircleAlert, CircleCheck, Film, LoaderCircle, X } from 'lucide-react';
import { formatBytes } from '../lib/format';
import { uploadSpeed, useUploads, type UploadItem } from '../lib/uploads';

function statusText(item: UploadItem): string {
  switch (item.status) {
    case 'queued':
      return 'wartet';
    case 'uploading':
      return item.total ? `${Math.floor((item.sent / item.total) * 100)} %` : 'lädt…';
    case 'done':
      return formatBytes(item.total);
    case 'canceled':
      return 'abgebrochen';
    case 'error':
      return 'Fehler';
  }
}

function detail(item: UploadItem): string | null {
  if (item.status === 'error') return item.error ?? null;
  if (item.followUp) return item.followUp.text;
  if (item.status !== 'uploading') return item.note ?? null;
  const speed = uploadSpeed(item);
  const parts = [formatBytes(item.total)];
  if (speed) {
    parts.push(`${formatBytes(speed)}/s`);
    const rest = (item.total - item.sent) / speed;
    if (rest > 1) parts.push(`noch ${rest < 90 ? `${Math.round(rest)} s` : `${Math.round(rest / 60)} min`}`);
  }
  if (item.note) parts.push(item.note);
  return parts.join(' · ');
}

/** Upload queue shown in the library dock. */
export function UploadList({ kinds }: { kinds?: UploadItem['kind'][] }) {
  const { items, cancel, clearFinished } = useUploads();
  const list = kinds ? items.filter((i) => kinds.includes(i.kind)) : items;
  const finished = list.some((i) => i.status === 'done' || i.status === 'error' || i.status === 'canceled');

  if (list.length === 0) {
    return <p className="px-3.5 py-6 text-center text-xs text-muted">Keine Uploads in dieser Sitzung. Ziehe ein Video ins Fenster oder nutze „Neuer Post“.</p>;
  }
  const failed = (item: UploadItem) => item.status === 'error' || item.followUp?.state === 'error';

  return (
    <div className="flex flex-col">
      <ul className="m-0 flex list-none flex-col p-0" aria-label="Uploads">
        {list.map((item) => (
          <li key={item.id} className="flex flex-col gap-1.5 border-b border-line px-3.5 py-3">
            <div className="flex min-w-0 items-center gap-2 text-xs">
              {failed(item) ? (
                <CircleAlert aria-hidden="true" className="size-4 shrink-0 text-danger" />
              ) : item.followUp?.state === 'pending' ? (
                <LoaderCircle aria-hidden="true" className="size-4 shrink-0 animate-spin text-muted" />
              ) : item.status === 'done' ? (
                <CircleCheck aria-hidden="true" className="size-4 shrink-0 text-success" />
              ) : (
                <Film aria-hidden="true" className="size-4 shrink-0 text-muted" />
              )}
              <span className="min-w-0 truncate font-mono" title={item.path}>
                {item.name}
              </span>
              <span className={cn('ml-auto shrink-0 font-mono text-muted', item.status === 'error' && 'text-danger')}>{statusText(item)}</span>
              {(item.status === 'uploading' || item.status === 'queued') && (
                <Button variant="ghost" size="icon" className="size-5 [&_svg]:size-3.5" aria-label={`Upload ${item.name} abbrechen`} onClick={() => cancel(item.id)}>
                  <X />
                </Button>
              )}
            </div>
            {(item.status === 'uploading' || item.status === 'queued') && (
              <Progress value={item.total ? (item.sent / item.total) * 100 : 0} label={`Upload ${item.name}`} />
            )}
            {(detail(item) || item.followUp?.action) && (
              <div className="flex min-w-0 items-center gap-2">
                <span className={cn('min-w-0 flex-1 text-[11px] text-muted', failed(item) && 'text-danger', item.followUp?.state === 'done' && 'text-success')}>{detail(item)}</span>
                {item.followUp?.action && (
                  <Button size="sm" variant={item.followUp.state === 'error' ? 'default' : 'link'} className="shrink-0" onClick={item.followUp.action.run}>
                    {item.followUp.action.label}
                  </Button>
                )}
              </div>
            )}
          </li>
        ))}
      </ul>
      {finished && (
        <Button variant="link" size="sm" className="self-start px-3.5 py-3" onClick={clearFinished}>
          Abgeschlossene ausblenden
        </Button>
      )}
    </div>
  );
}
