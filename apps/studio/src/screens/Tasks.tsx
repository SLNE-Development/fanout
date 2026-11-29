/**
 * "Zu erledigen": things Fanout cannot post by itself (YouTube community posts). Each task carries the prepared
 * text, images and poll, a button that opens YouTube Studio, and "Erledigt".
 */
import { formatAbsolute, formatRelative } from '@fanout/ui/format';
import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader } from '@fanout/ui/components/card';
import { useConfirm } from '@fanout/ui/components/confirm';
import { CopyButton } from '@fanout/ui/components/copy';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Input } from '@fanout/ui/components/input';
import { Segmented } from '@fanout/ui/components/misc';
import { EmptyState, ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { useMutation, useQuery } from '@tanstack/react-query';
import { save } from '@tauri-apps/plugin-dialog';
import { openUrl } from '@tauri-apps/plugin-opener';
import { Check, CircleCheckBig, Download, ExternalLink, X } from 'lucide-react';
import { useState } from 'react';
import { Main } from '../components/Shell';
import { ChannelLabel } from '../components/ui';
import { files, hub, type Media } from '../lib/hub';
import { community, communityKeys, type ManualTask } from '../lib/hub/community';
import { cachedBlobUrl } from '../lib/media';
import { invalidatePosts, queryClient } from '../lib/query';
import { useRouter } from '../lib/router';

/** Number of open tasks for the navigation badge. */
export function useOpenTasks() {
  return useQuery({ queryKey: communityKeys.manualTasks('open'), queryFn: () => community.manualTasks('open'), refetchInterval: 120_000, retry: false });
}

function TaskImage({ media }: { media: Media }) {
  const { fail } = useToast();
  const src = useQuery({ queryKey: ['media-blob', media.id], queryFn: () => cachedBlobUrl(hub.mediaContentPath(media.id)), staleTime: Infinity, retry: false });
  const download = async () => {
    const target = await save({ defaultPath: media.filename });
    if (!target) return;
    await files.saveDownload(hub.mediaContentPath(media.id), target).catch((err) => fail('Bild konnte nicht gespeichert werden', err));
  };
  return (
    <div className="flex flex-col items-center gap-1">
      <div className="size-20 overflow-hidden rounded-sm border border-line bg-surface-sunken">{src.data && <img src={src.data} alt={media.filename} className="size-full object-cover" />}</div>
      <Button size="sm" variant="ghost" onClick={() => void download()}>
        <Download />
        Speichern
      </Button>
    </div>
  );
}

function TaskCard({ task }: { task: ManualTask }) {
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const { navigate } = useRouter();
  const [doneOpen, setDoneOpen] = useState(false);
  const [link, setLink] = useState('');
  const refresh = () => {
    void queryClient.invalidateQueries({ queryKey: communityKeys.allManualTasks });
    invalidatePosts(task.post_id);
  };
  const done = useMutation({
    mutationFn: () => community.completeTask(task.id, link.trim() || undefined),
    onSuccess: () => {
      setDoneOpen(false);
      refresh();
      toast({ tone: 'success', title: 'Als erledigt markiert', description: task.payload.post_title });
    },
    onError: (err) => fail('Konnte nicht abgeschlossen werden', err),
  });
  const validLink = !link.trim() || /^https:\/\/\S+$/.test(link.trim());
  const open = task.status === 'open';
  const due = new Date(task.due_at).getTime() <= Date.now();

  return (
    <Card>
      <CardHeader
        title={task.payload.post_title || 'Community-Beitrag'}
        meta={
          <span className="flex items-center gap-2">
            <ChannelLabel channel={task.channel} />
            <span title={formatAbsolute(task.due_at)}>fällig {formatRelative(task.due_at)}</span>
          </span>
        }
        actions={
          open ? (
            <>
              {due && <Badge tone="warning">jetzt posten</Badge>}
              <Button onClick={() => void openUrl(task.deep_link)}>
                <ExternalLink />
                In YouTube Studio öffnen
              </Button>
              <Button variant="primary" onClick={() => setDoneOpen(true)}>
                <Check />
                Erledigt
              </Button>
            </>
          ) : (
            <Badge tone={task.status === 'done' ? 'success' : 'muted'}>{task.status === 'done' ? 'erledigt' : 'verworfen'}</Badge>
          )
        }
      />
      <CardBody className="flex flex-col gap-3">
        <div className="flex items-start gap-2">
          <p className="min-w-0 flex-1 rounded-sm bg-surface-sunken p-2.5 text-sm whitespace-pre-wrap">{task.payload.text || <span className="text-muted">(kein Text)</span>}</p>
          {task.payload.text && <CopyButton value={task.payload.text} label="Text kopieren" />}
        </div>
        {task.payload.poll_options.length > 0 && (
          <div className="flex flex-col gap-1">
            <span className="text-ui font-semibold">Umfrage</span>
            <ol className="m-0 flex list-decimal flex-col gap-0.5 pl-5 text-sm">
              {task.payload.poll_options.map((o) => (
                <li key={o}>{o}</li>
              ))}
            </ol>
          </div>
        )}
        {task.images.length > 0 && (
          <div className="flex flex-wrap gap-2">
            {task.images.map((m) => (
              <TaskImage key={m.id} media={m} />
            ))}
          </div>
        )}
        <div className="flex gap-2">
          <Button variant="link" onClick={() => void navigate({ name: 'composer', postId: task.post_id })}>
            Post öffnen
          </Button>
          {open && (
            <Button
              variant="ghost"
              onClick={() =>
                void confirm({
                  title: 'Aufgabe verwerfen?',
                  description: 'Der Beitrag gilt dann als nicht gepostet und der Kanal wird als fehlgeschlagen markiert.',
                  confirmLabel: 'Verwerfen',
                  danger: true,
                  onConfirm: async () => {
                    await community.dismissTask(task.id);
                    refresh();
                  },
                })
              }
            >
              <X />
              Verwerfen
            </Button>
          )}
        </div>
      </CardBody>
      <Dialog
        open={doneOpen}
        onOpenChange={setDoneOpen}
        title="Beitrag gepostet?"
        description="Optional den Link zum Beitrag eintragen – dann ist er im Post verlinkt."
        footer={
          <>
            <Button onClick={() => setDoneOpen(false)}>Abbrechen</Button>
            <Button variant="primary" disabled={!validLink || done.isPending} onClick={() => done.mutate()}>
              {done.isPending ? <Spinner /> : <Check />}
              Als erledigt markieren
            </Button>
          </>
        }
      >
        <Field label="Link zum Beitrag (optional)" htmlFor={`task-link-${task.id}`} error={validLink ? undefined : 'Bitte einen Link mit https:// eintragen.'}>
          <Input id={`task-link-${task.id}`} value={link} onChange={(e) => setLink(e.target.value)} placeholder="https://www.youtube.com/post/…" />
        </Field>
      </Dialog>
    </Card>
  );
}

export function Tasks() {
  const [status, setStatus] = useState<'open' | 'all'>('open');
  const tasks = useQuery({ queryKey: communityKeys.manualTasks(status), queryFn: () => community.manualTasks(status) });
  return (
    <Main label="Zu erledigen" className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-3">
        <div className="flex flex-col gap-1">
          <h1 className="text-xl font-semibold">Zu erledigen</h1>
          <p className="text-xs text-muted">Beiträge, die YouTube nicht automatisch posten lässt. Inhalt kopieren, in YouTube Studio posten, hier abhaken.</p>
        </div>
        <Segmented
          name="task-status"
          label="Aufgaben filtern"
          value={status}
          onChange={setStatus}
          options={[
            { value: 'open', label: 'Offen' },
            { value: 'all', label: 'Alle' },
          ]}
        />
      </div>
      {tasks.isPending ? (
        <LoadingState />
      ) : tasks.isError && !tasks.data ? (
        <ErrorState error={tasks.error} onRetry={() => void tasks.refetch()} />
      ) : tasks.data.length === 0 ? (
        <EmptyState icon={<CircleCheckBig />} title="Nichts zu tun" description="Sobald ein geplanter Community-Beitrag fällig ist, erscheint er hier." />
      ) : (
        tasks.data.map((t) => <TaskCard key={t.id} task={t} />)
      )}
    </Main>
  );
}
