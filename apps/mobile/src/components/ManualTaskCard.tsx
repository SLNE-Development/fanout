import { PlatformDot } from '@fanout/ui/components/misc';
import { Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { formatAbsolute, formatRelative } from '@fanout/ui/format';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { Check, Copy, ExternalLink, ListChecks, Megaphone } from 'lucide-react';
import { api, keys, type ManualTask } from '../api';
import { canOnAll, useMe } from '../auth';
import { TouchButton } from './common';

/**
 * A due YouTube community post: the prepared text (copyable), the poll answers, a link to the channel's posts tab
 * and "Erledigt" for people who may publish on that channel.
 */
export function ManualTaskCard({ task }: { task: ManualTask }) {
  const me = useMe();
  const toast = useToast();
  const queryClient = useQueryClient();
  const mayFinish = canOnAll(me, 'post.publish', [task.channel.id]);
  const done = useMutation({
    mutationFn: () => api.manualTaskDone(task.id),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: keys.manualTasks });
      void queryClient.invalidateQueries({ queryKey: keys.postsAll });
      void queryClient.invalidateQueries({ queryKey: keys.post(task.post_id) });
      toast.success('Als gepostet markiert');
    },
    onError: (e) => toast.fail('Markieren fehlgeschlagen', e),
  });
  const text = task.payload.text || task.payload.post_title;
  const poll = task.payload.poll_options ?? [];

  async function copy() {
    try {
      await navigator.clipboard.writeText(poll.length ? `${text}\n\n${poll.map((o) => `- ${o}`).join('\n')}` : text);
      toast.success('Text kopiert');
    } catch {
      toast.fail('Kopieren nicht möglich', new Error('Den Text bitte von Hand markieren.'));
    }
  }

  return (
    <article className="flex flex-col gap-2 rounded-lg border border-warning/40 bg-surface p-3">
      <div className="flex items-start gap-3">
        <span className="grid size-10 shrink-0 place-items-center rounded-md bg-warning-soft text-warning">
          <Megaphone aria-hidden="true" className="size-5" />
        </span>
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <p className="font-semibold">{task.title}</p>
          <p className="truncate text-sm">{task.payload.post_title}</p>
          <p className="flex flex-wrap items-center gap-x-2 text-xs text-muted">
            <PlatformDot platform={task.channel.platform} label={task.channel.display_name} />
            <span title={formatAbsolute(task.due_at)}>fällig {formatRelative(task.due_at)}</span>
          </p>
        </div>
      </div>
      {text && <p className="line-clamp-4 rounded-md bg-surface-sunken px-3 py-2 text-sm break-words whitespace-pre-wrap">{text}</p>}
      {poll.length > 0 && (
        <ul className="flex flex-col gap-1" aria-label="Umfrage">
          {poll.map((o) => (
            <li key={o} className="flex items-center gap-2 text-sm">
              <ListChecks aria-hidden="true" className="size-4 text-muted" />
              {o}
            </li>
          ))}
        </ul>
      )}
      {task.images.length > 0 && (
        <p className="text-xs text-muted">{task.images.length === 1 ? '1 Bild' : `${task.images.length} Bilder`} – in Fanout Studio herunterladen</p>
      )}
      <div className="flex flex-wrap gap-2">
        <TouchButton variant="ghost" className="h-10" onClick={() => void copy()}>
          <Copy aria-hidden="true" />
          Text kopieren
        </TouchButton>
        <a
          href={task.deep_link}
          target="_blank"
          rel="noreferrer noopener"
          className="inline-flex h-10 items-center gap-1.5 rounded-md border border-line px-3 text-sm font-medium text-primary"
        >
          <ExternalLink aria-hidden="true" className="size-4" />
          In YouTube öffnen
        </a>
        {mayFinish && (
          <TouchButton variant="primary" className="ml-auto h-10" disabled={done.isPending} onClick={() => done.mutate()}>
            {done.isPending ? <Spinner /> : <Check aria-hidden="true" />}
            Erledigt
          </TouchButton>
        )}
      </div>
    </article>
  );
}
