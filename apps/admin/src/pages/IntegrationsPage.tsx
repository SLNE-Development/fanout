/**
 * "Integrationen": Discord and Slack webhooks that receive notifications from the Hub – which events, a test
 * message, and the log of recent deliveries.
 */
import { ActionMenu } from '@fanout/ui/components/action-menu';
import { Badge, type BadgeTone } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { useConfirm } from '@fanout/ui/components/confirm';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Input } from '@fanout/ui/components/input';
import { Segmented } from '@fanout/ui/components/misc';
import { EmptyState, ErrorState, InlineError, LoadingState, Spinner } from '@fanout/ui/components/state';
import { Switch } from '@fanout/ui/components/switch';
import { Table, Td, Th } from '@fanout/ui/components/table';
import { RelativeTime } from '@fanout/ui/components/time';
import { useToast } from '@fanout/ui/components/toast';
import { formatAbsolute } from '@fanout/ui/format';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { BellRing, Ellipsis, History, Pencil, Plus, Send, Trash2 } from 'lucide-react';
import { useState } from 'react';
import { api, keys, type DeliveryStatus, type Webhook, type WebhookEvent, type WebhookKind } from '../api';
import { Page } from '../components/AppShell';
import { PageHeader } from '../components/common';
import { WEBHOOK_EVENT_LABEL } from '../labels';

const KIND_LABEL: Record<WebhookKind, string> = { discord: 'Discord', slack: 'Slack' };
const STATUS: Record<DeliveryStatus, { label: string; tone: BadgeTone }> = {
  queued: { label: 'wartet', tone: 'muted' },
  sent: { label: 'zugestellt', tone: 'success' },
  failed: { label: 'fehlgeschlagen', tone: 'danger' },
};
const URL_HELP: Record<WebhookKind, string> = {
  discord: 'In Discord: Servereinstellungen → Integrationen → Webhooks → „Webhook-URL kopieren“. Beginnt mit https://discord.com/api/webhooks/',
  slack: 'In Slack: App „Incoming Webhooks“ hinzufügen und Kanal wählen. Beginnt mit https://hooks.slack.com/',
};

function validUrl(kind: WebhookKind, url: string): boolean {
  const u = url.trim();
  if (kind === 'discord') return /^https:\/\/((ptb|canary)\.)?(discord|discordapp)\.com\/api\/webhooks\/\S+$/.test(u);
  return /^https:\/\/hooks\.slack\.com\/(services|workflows|triggers)\/\S+$/.test(u);
}

function useEventLabels() {
  const events = useQuery({ queryKey: keys.webhookEvents, queryFn: api.webhookEvents, staleTime: Infinity });
  const list = events.data ?? (Object.keys(WEBHOOK_EVENT_LABEL) as WebhookEvent[]).map((key) => ({ key, label: WEBHOOK_EVENT_LABEL[key]! }));
  const label = (key: string) => list.find((e) => e.key === key)?.label ?? WEBHOOK_EVENT_LABEL[key] ?? key;
  return { list, label };
}

function WebhookDialog({ hook, onClose }: { hook: Webhook | null; onClose: () => void }) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const events = useEventLabels();
  const [name, setName] = useState(hook?.name ?? '');
  const [kind, setKind] = useState<WebhookKind>(hook?.kind ?? 'discord');
  const [url, setUrl] = useState('');
  const [selected, setSelected] = useState<Set<WebhookEvent>>(new Set(hook?.events ?? events.list.map((e) => e.key)));
  const [active, setActive] = useState(hook?.active ?? true);
  const urlRequired = !hook || kind !== hook.kind;
  const urlOk = url.trim() ? validUrl(kind, url) : !urlRequired;

  const save = useMutation({
    mutationFn: () => {
      const base = { name: name.trim(), kind, events: [...selected], active };
      if (hook) return api.updateWebhook(hook.id, url.trim() ? { ...base, url: url.trim() } : base);
      return api.createWebhook({ ...base, url: url.trim() });
    },
    onSuccess: (saved) => {
      void queryClient.invalidateQueries({ queryKey: keys.webhooks });
      toast.success(hook ? 'Webhook gespeichert' : 'Webhook angelegt', saved.name);
      onClose();
    },
  });

  const toggle = (key: WebhookEvent, on: boolean) =>
    setSelected((s) => {
      const n = new Set(s);
      if (on) n.add(key);
      else n.delete(key);
      return n;
    });

  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={hook ? 'Webhook bearbeiten' : 'Neuer Webhook'}
      description="Der Hub schickt eine kurze Nachricht in den Kanal, ohne jemanden zu erwähnen."
      className="w-[560px]"
      footer={
        <>
          <Button onClick={onClose}>Abbrechen</Button>
          <Button variant="primary" disabled={!name.trim() || !urlOk || selected.size === 0 || save.isPending} onClick={() => save.mutate()}>
            {save.isPending && <Spinner />}
            Speichern
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3.5">
        <Field label="Name" htmlFor="wh-name">
          <Input id="wh-name" value={name} maxLength={100} onChange={(e) => setName(e.target.value)} placeholder="z. B. #social-team" />
        </Field>
        <div className="flex flex-col gap-1.5">
          <span className="text-ui font-semibold">Dienst</span>
          <Segmented
            name="wh-kind"
            label="Dienst"
            value={kind}
            onChange={setKind}
            options={[
              { value: 'discord', label: 'Discord' },
              { value: 'slack', label: 'Slack' },
            ]}
          />
        </div>
        <Field
          label={hook && !urlRequired ? 'Webhook-Adresse (leer lassen, um sie zu behalten)' : 'Webhook-Adresse'}
          htmlFor="wh-url"
          help={URL_HELP[kind]}
          error={url.trim() && !validUrl(kind, url) ? `Das ist keine ${KIND_LABEL[kind]}-Webhook-Adresse.` : undefined}
        >
          <Input id="wh-url" type="password" autoComplete="off" value={url} onChange={(e) => setUrl(e.target.value)} placeholder={hook ? `gespeichert: ${hook.url_hint}` : 'https://…'} />
        </Field>
        <div className="flex flex-col gap-1.5">
          <span className="text-ui font-semibold">Benachrichtigen bei</span>
          {events.list.map((e) => (
            <label key={e.key} className="flex cursor-pointer items-center gap-2 text-sm">
              <Checkbox checked={selected.has(e.key)} onCheckedChange={(v) => toggle(e.key, !!v)} />
              {e.label}
            </label>
          ))}
        </div>
        <label className="flex cursor-pointer items-center gap-2.5 text-sm">
          <Switch checked={active} onCheckedChange={(v) => setActive(v)} />
          Aktiv
        </label>
        <InlineError error={save.error} />
      </div>
    </Dialog>
  );
}

function DeliveriesDialog({ hook, onClose }: { hook: Webhook; onClose: () => void }) {
  const deliveries = useQuery({ queryKey: keys.deliveries(hook.id), queryFn: () => api.webhookDeliveries(hook.id), refetchInterval: 15_000 });
  const events = useEventLabels();
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()} title={`Zustellungen · ${hook.name}`} description="Die letzten 50 Nachrichten. Fehlgeschlagene werden bis zu fünfmal erneut versucht." className="w-[720px]" footer={<Button onClick={onClose}>Schließen</Button>}>
      {deliveries.isPending ? (
        <LoadingState />
      ) : deliveries.isError ? (
        <ErrorState error={deliveries.error} onRetry={() => void deliveries.refetch()} />
      ) : deliveries.data.length === 0 ? (
        <EmptyState icon={<History />} title="Noch keine Zustellungen" description="Sobald ein gewähltes Ereignis eintritt, erscheint es hier." />
      ) : (
        <div className="max-h-[420px] overflow-auto rounded-sm border border-line">
          <Table>
            <thead>
              <tr>
                <Th>Zeit</Th>
                <Th>Ereignis</Th>
                <Th>Status</Th>
                <Th>Versuche</Th>
                <Th>Hinweis</Th>
              </tr>
            </thead>
            <tbody>
              {deliveries.data.map((d) => (
                <tr key={d.id}>
                  <Td className="whitespace-nowrap">
                    <RelativeTime value={d.created_at} />
                  </Td>
                  <Td>{events.label(d.event)}</Td>
                  <Td>
                    <Badge tone={STATUS[d.status].tone}>{STATUS[d.status].label}</Badge>
                  </Td>
                  <Td className="font-mono">{d.attempts}</Td>
                  <Td className="text-xs text-muted">
                    {d.last_error ?? (d.status === 'queued' ? <span title={formatAbsolute(d.next_attempt_at)}>nächster Versuch <RelativeTime value={d.next_attempt_at} /></span> : d.sent_at ? <span title={formatAbsolute(d.sent_at)}>zugestellt</span> : '')}
                  </Td>
                </tr>
              ))}
            </tbody>
          </Table>
        </div>
      )}
    </Dialog>
  );
}

export function IntegrationsPage() {
  const queryClient = useQueryClient();
  const toast = useToast();
  const confirm = useConfirm();
  const hooks = useQuery({ queryKey: keys.webhooks, queryFn: api.webhooks });
  const events = useEventLabels();
  const [editing, setEditing] = useState<Webhook | null | 'new'>(null);
  const [log, setLog] = useState<Webhook | null>(null);
  const [testing, setTesting] = useState<string | null>(null);

  const test = async (h: Webhook) => {
    setTesting(h.id);
    try {
      await api.testWebhook(h.id);
      toast.success('Testnachricht gesendet', `Schau in ${KIND_LABEL[h.kind]} nach, ob sie angekommen ist.`);
    } catch (err) {
      toast.fail('Testnachricht nicht zugestellt', err);
    } finally {
      setTesting(null);
      void queryClient.invalidateQueries({ queryKey: keys.webhooks });
    }
  };

  const toggleActive = useMutation({
    mutationFn: (h: Webhook) => api.updateWebhook(h.id, { active: !h.active }),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: keys.webhooks }),
    onError: (err) => toast.fail('Konnte nicht geändert werden', err),
  });

  const remove = (h: Webhook) =>
    void confirm({
      title: 'Webhook löschen?',
      description: `„${h.name}“ bekommt keine Nachrichten mehr; das Zustellungsprotokoll wird mitgelöscht.`,
      confirmLabel: 'Löschen',
      danger: true,
      onConfirm: async () => {
        await api.deleteWebhook(h.id);
        void queryClient.invalidateQueries({ queryKey: keys.webhooks });
      },
    });

  return (
    <Page>
      <PageHeader
        title="Integrationen"
        count={hooks.data?.length}
        description="Benachrichtigungen in Discord oder Slack: wenn etwas veröffentlicht wurde oder fehlschlug, eine Freigabe ansteht, ein Community-Beitrag von Hand gepostet werden muss oder ein Titel-Test fertig ist."
        actions={
          <Button variant="primary" onClick={() => setEditing('new')}>
            <Plus />
            Webhook hinzufügen
          </Button>
        }
      />
      <div className="overflow-hidden rounded-md border border-line bg-surface">
        {hooks.isPending ? (
          <LoadingState label="Integrationen werden geladen…" />
        ) : hooks.isError ? (
          <ErrorState error={hooks.error} onRetry={() => void hooks.refetch()} />
        ) : hooks.data.length === 0 ? (
          <EmptyState
            icon={<BellRing />}
            title="Noch keine Benachrichtigungen"
            description="Füge einen Discord- oder Slack-Webhook hinzu, damit das Team mitbekommt, was im Hub passiert."
            action={
              <Button variant="primary" onClick={() => setEditing('new')}>
                <Plus />
                Webhook hinzufügen
              </Button>
            }
          />
        ) : (
          <div className="overflow-x-auto">
            <Table>
              <thead>
                <tr>
                  <Th>Name</Th>
                  <Th>Ereignisse</Th>
                  <Th>Letzte Zustellung</Th>
                  <Th>Aktiv</Th>
                  <Th />
                </tr>
              </thead>
              <tbody>
                {hooks.data.map((h) => (
                  <tr key={h.id}>
                    <Td>
                      <div className="flex flex-col">
                        <span className="font-semibold">{h.name}</span>
                        <span className="text-xs text-muted">
                          {KIND_LABEL[h.kind]} · <span className="font-mono">{h.url_hint}</span>
                        </span>
                      </div>
                    </Td>
                    <Td className="max-w-[340px]">
                      <div className="flex flex-wrap gap-1">
                        {h.events.length === events.list.length ? (
                          <Badge tone="muted">alle Ereignisse</Badge>
                        ) : (
                          h.events.map((e) => (
                            <Badge key={e} tone={e === 'manual_task' || e === 'abtest_finished' ? 'accent' : 'muted'}>
                              {events.label(e)}
                            </Badge>
                          ))
                        )}
                      </div>
                    </Td>
                    <Td>
                      {h.last_status ? (
                        <div className="flex flex-col gap-0.5">
                          <span className="flex items-center gap-1.5">
                            <Badge tone={STATUS[h.last_status].tone}>{STATUS[h.last_status].label}</Badge>
                            {h.last_at && <RelativeTime value={h.last_at} className="text-xs text-muted" />}
                          </span>
                          {h.last_error && <span className="max-w-[260px] truncate text-xs text-danger" title={h.last_error}>{h.last_error}</span>}
                        </div>
                      ) : (
                        <span className="text-xs text-muted">noch keine</span>
                      )}
                    </Td>
                    <Td>
                      <Switch aria-label={`${h.name} aktiv`} checked={h.active} disabled={toggleActive.isPending} onCheckedChange={() => toggleActive.mutate(h)} />
                    </Td>
                    <Td>
                      <span className="flex justify-end gap-1.5">
                        <Button size="sm" onClick={() => void test(h)} disabled={testing !== null}>
                          {testing === h.id ? <Spinner /> : <Send />}
                          Test senden
                        </Button>
                        <ActionMenu
                          label={`Aktionen für ${h.name}`}
                          trigger={<Ellipsis />}
                          items={[
                            { label: 'Bearbeiten', icon: <Pencil />, onSelect: () => setEditing(h) },
                            { label: 'Zustellungen', icon: <History />, onSelect: () => setLog(h) },
                            { label: 'Löschen', icon: <Trash2 />, danger: true, separated: true, onSelect: () => remove(h) },
                          ]}
                        />
                      </span>
                    </Td>
                  </tr>
                ))}
              </tbody>
            </Table>
          </div>
        )}
      </div>
      {editing !== null && <WebhookDialog key={editing === 'new' ? 'new' : editing.id} hook={editing === 'new' ? null : editing} onClose={() => setEditing(null)} />}
      {log && <DeliveriesDialog hook={log} onClose={() => setLog(null)} />}
    </Page>
  );
}
