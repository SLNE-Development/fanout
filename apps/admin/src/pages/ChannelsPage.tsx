import { Menu, MenuItem } from '@fanout/ui/components/action-menu';
import { Badge } from '@fanout/ui/components/badge';
import { Button, buttonVariants } from '@fanout/ui/components/button';
import { Chip } from '@fanout/ui/components/chip';
import { ConfirmDialog } from '@fanout/ui/components/confirm';
import { CopyButton } from '@fanout/ui/components/copy';
import { Input, Label } from '@fanout/ui/components/input';
import { PLATFORM_LABEL, PlatformDot } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { EmptyState, ErrorState, InlineError, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { formatAbsolute, formatDate, formatDateTime, formatDistance } from '@fanout/ui/format';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { ChevronDown, Link2 } from 'lucide-react';
import { type FormEvent, type ReactNode, useId, useRef, useState } from 'react';
import { api, type Channel, type Group, keys, type Platform, type PlatformApp, PLATFORMS } from '../api';
import { PERM, useCan, useCurrentUser } from '../auth';
import { Page } from '../components/AppShell';
import { PageHeader, PermissionName, QueryError } from '../components/common';
import { oauthErrorText } from '../labels';
import { setSearchParams, useLocation } from '../router';

/** What each developer console calls the values. Instagram (Facebook Login for Business) also needs the login configuration. */
const CREDENTIAL_LABELS: Record<Platform, string[]> = {
  youtube: ['Client-ID', 'Client-Secret'],
  tiktok: ['Client-Key', 'Client-Secret'],
  instagram: ['App-ID', 'App-Secret', 'Konfigurations-ID (Facebook Login for Business)'],
};

function needsConfigId(platform: Platform) {
  return platform === 'instagram';
}

function joinLabels(labels: string[]) {
  return labels.length > 1 ? `${labels.slice(0, -1).join(', ')} und ${labels[labels.length - 1]}` : labels.join('');
}

const STATUS: Record<Channel['status'], { label: string; tone: 'success' | 'warning' | 'danger' }> = {
  connected: { label: 'Verbunden', tone: 'success' },
  expiring: { label: 'Läuft bald ab', tone: 'warning' },
  expired: { label: 'Abgelaufen', tone: 'danger' },
};

function platformOrder(p: Platform) {
  return PLATFORMS.indexOf(p);
}

/** Starts the OAuth flow for a platform and hands the browser over to the platform's consent page. */
function useConnect() {
  const toast = useToast();
  return useMutation({
    mutationFn: (platform: Platform) => api.startOAuth(platform),
    onSuccess: ({ url }) => {
      window.location.href = url;
    },
    onError: (e) => toast.error('Verbinden konnte nicht gestartet werden', e),
  });
}

export function ChannelsPage() {
  const can = useCan();
  const canManage = can(PERM.channelManage);
  // App credentials redirect every OAuth flow, so only global admins may change them.
  const me = useCurrentUser();
  const canEditApps = canManage && me.is_admin;
  const platforms = useQuery({ queryKey: keys.platforms, queryFn: api.platforms });
  const channels = useQuery({ queryKey: keys.channels, queryFn: api.channels });
  const groups = useQuery({ queryKey: keys.groups, queryFn: api.groups, enabled: can(PERM.userManage) });
  const connect = useConnect();
  const { search } = useLocation();

  const connected = search.get('connected');
  const connectedNames = search.get('name');
  const oauthError = search.get('error');

  function dismissNotice() {
    setSearchParams({ connected: null, name: null, error: null });
  }

  const apps = [...(platforms.data ?? [])].sort((a, b) => platformOrder(a.platform) - platformOrder(b.platform));
  const sortedChannels = [...(channels.data ?? [])].sort(
    (a, b) => platformOrder(a.platform) - platformOrder(b.platform) || a.display_name.localeCompare(b.display_name, 'de'),
  );

  return (
    <Page>
      <PageHeader
        title="Kanäle"
        description="Ein Kanal ist ein verbundenes Konto. App-Zugänge und Konto-Tokens liegen verschlüsselt in der Datenbank des Hubs."
        actions={
          canManage && (
            <Menu
              triggerClassName={buttonVariants({ variant: 'primary' })}
              trigger={
                <>
                  {connect.isPending ? <Spinner /> : <Link2 aria-hidden="true" className="size-4" />}
                  Kanal verbinden
                  <ChevronDown aria-hidden="true" className="size-3.5" />
                </>
              }
            >
              {PLATFORMS.map((p) => {
                const app = platforms.data?.find((a) => a.platform === p);
                const configured = app?.configured ?? false;
                return (
                  <MenuItem
                    key={p}
                    disabled={!configured || connect.isPending}
                    onSelect={() => connect.mutate(p)}
                    hint={configured ? undefined : 'nicht eingerichtet'}
                  >
                    <PlatformDot platform={p} />
                  </MenuItem>
                );
              })}
            </Menu>
          )
        }
      />

      {connected && (PLATFORMS as string[]).includes(connected) && (
        <Notice tone="success" role="status" onDismiss={dismissNotice}>
          {connectedNames ? (
            <>
              <b>{connectedNames}</b> ({PLATFORM_LABEL[connected as Platform]}) wurde verbunden.
            </>
          ) : (
            <>
              <b>{PLATFORM_LABEL[connected as Platform]}</b>-Konto wurde verbunden.
            </>
          )}
        </Notice>
      )}
      {oauthError && (
        <Notice tone="danger" role="alert" title="Verbinden fehlgeschlagen" onDismiss={dismissNotice}>
          <span title={oauthError}>{oauthErrorText(oauthError)}</span>
        </Notice>
      )}

      <section className="rounded-md border border-line bg-surface" aria-labelledby="platform-apps">
        <div className="flex flex-wrap items-center gap-2.5 px-3.5 py-3">
          <h2 id="platform-apps" className="text-title font-semibold">
            Plattform-Apps
          </h2>
          <span className="text-xs text-muted">aus der Entwicklerkonsole der Plattform – verschlüsselt gespeichert, nie wieder angezeigt</span>
        </div>
        {platforms.isPending ? (
          <LoadingState className="border-t border-line py-6" />
        ) : platforms.isError ? (
          <ErrorState className="border-t border-line" error={platforms.error} onRetry={() => void platforms.refetch()} />
        ) : (
          apps.map((app) => <PlatformAppRow key={app.platform} app={app} canManage={canEditApps} />)
        )}
      </section>

      {channels.isPending ? (
        <LoadingState label="Kanäle werden geladen…" />
      ) : channels.isError ? (
        <div className="rounded-md border border-line bg-surface">
          <ErrorState error={channels.error} onRetry={() => void channels.refetch()} />
        </div>
      ) : sortedChannels.length === 0 ? (
        <div className="rounded-md border border-line bg-surface">
          <EmptyState
            icon={<Link2 />}
            title="Noch keine Kanäle verbunden"
            description={
              canManage
                ? 'Verbinde ein YouTube-, TikTok- oder Instagram-Konto. Die Plattform fragt dich dabei nach der Freigabe.'
                : (
                    <>
                      Zum Verbinden fehlt dir das Recht <PermissionName permission={PERM.channelManage} />.
                    </>
                  )
            }
          />
        </div>
      ) : (
        <>
          {groups.isError && <QueryError what="Gruppen" error={groups.error} onRetry={() => void groups.refetch()} className="max-w-3xl" />}
          <div className="grid grid-cols-[repeat(auto-fill,minmax(300px,1fr))] gap-4">
            {sortedChannels.map((c) => (
              <ChannelCard key={c.id} channel={c} groups={groups.data} canManage={canManage} connect={connect} />
            ))}
          </div>
        </>
      )}
    </Page>
  );
}

function PlatformAppRow({ app, canManage }: { app: PlatformApp; canManage: boolean }) {
  const toast = useToast();
  const queryClient = useQueryClient();
  const [editing, setEditing] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const redirectRef = useRef<HTMLSpanElement>(null);
  const label = PLATFORM_LABEL[app.platform];

  const remove = useMutation({
    mutationFn: () => api.deletePlatformApp(app.platform),
    onSuccess: async () => {
      setConfirming(false);
      setEditing(false);
      await queryClient.invalidateQueries({ queryKey: keys.platforms });
      toast.success(`Zugangsdaten für ${label} wurden entfernt.`);
    },
  });

  const incomplete = !app.configured || (needsConfigId(app.platform) && !app.has_config_id);
  const showForm = canManage && (incomplete || editing);

  return (
    <div className="flex flex-col gap-2 border-t border-line px-3.5 py-2.5">
      <div className="flex min-w-0 flex-wrap items-center gap-3">
        <PlatformDot platform={app.platform} className="w-[120px] font-semibold" />
        {!app.configured ? (
          <Badge tone="warning">Zugangsdaten fehlen</Badge>
        ) : needsConfigId(app.platform) && !app.has_config_id ? (
          <Badge tone="warning">Konfigurations-ID fehlt</Badge>
        ) : (
          <Badge tone="success">Hinterlegt</Badge>
        )}
        {app.configured && app.updated_at && (
          <span className="text-xs text-muted">
            Hinterlegt am <span title={formatAbsolute(app.updated_at)}>{formatDateTime(app.updated_at)}</span> von {app.updated_by ? app.updated_by.name : 'unbekannt'}
          </span>
        )}
        <div className="ml-auto flex min-w-0 items-center gap-1">
          <span className="truncate font-mono text-xs text-muted" title={app.redirect_uri}>
            Redirect: <span ref={redirectRef}>{app.redirect_uri}</span>
          </span>
          <CopyButton value={app.redirect_uri} label={`Redirect-URI für ${label} kopieren`} target={redirectRef} />
          {canManage && app.configured && (
            <>
              {!editing && (
                <Button size="sm" onClick={() => setEditing(true)}>
                  Ändern
                </Button>
              )}
              <Button size="sm" variant="danger" onClick={() => setConfirming(true)}>
                Entfernen
              </Button>
            </>
          )}
        </div>
      </div>
      {incomplete && (
        <p className="pl-[132px] text-xs text-muted max-md:pl-0">
          {canManage
            ? app.platform === 'instagram'
              ? `Lege im Meta-Entwicklerportal eine App mit dem Instagram-Anwendungsfall an (API-Einrichtung mit Unified Login), erstelle eine Konfiguration, trage die Redirect-URI ein und hinterlege hier ${joinLabels(CREDENTIAL_LABELS[app.platform])}.`
              : `Lege in der Entwicklerkonsole von ${label} eine App an, trage dort die Redirect-URI ein und hinterlege hier ${joinLabels(CREDENTIAL_LABELS[app.platform])}.`
            : `Noch keine Zugangsdaten hinterlegt – das können nur Admins.`}
        </p>
      )}
      {showForm && <PlatformAppForm app={app} onDone={() => setEditing(false)} onCancel={incomplete ? undefined : () => setEditing(false)} />}

      <ConfirmDialog
        open={confirming}
        onOpenChange={(next) => {
          setConfirming(next);
          if (!next) remove.reset();
        }}
        title="Zugangsdaten entfernen?"
        confirmLabel="Entfernen"
        danger
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() => remove.mutate()}
        description={
          <>
            Die Zugangsdaten der <b>{label}</b>-App werden gelöscht. Verbundene Kanäle bleiben erhalten, aber neue Konten lassen sich erst wieder
            verbinden{app.platform === 'instagram' ? '' : ' und Tokens erst wieder erneuern'}, wenn neue Zugangsdaten hinterlegt sind.
          </>
        }
      />
    </div>
  );
}

/** Write-only form: the stored values are never sent back, so the fields always start empty. */
function PlatformAppForm({ app, onDone, onCancel }: { app: PlatformApp; onDone: () => void; onCancel?: () => void }) {
  const id = useId();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [clientId, setClientId] = useState('');
  const [clientSecret, setClientSecret] = useState('');
  const [configId, setConfigId] = useState('');
  const [idLabel, secretLabel, configLabel] = CREDENTIAL_LABELS[app.platform];
  const withConfig = needsConfigId(app.platform);
  const label = PLATFORM_LABEL[app.platform];
  const complete = clientId.trim() !== '' && clientSecret.trim() !== '' && (!withConfig || configId.trim() !== '');

  const save = useMutation({
    mutationFn: () =>
      api.savePlatformApp(app.platform, {
        client_id: clientId.trim(),
        client_secret: clientSecret.trim(),
        ...(withConfig ? { config_id: configId.trim() } : {}),
      }),
    onSuccess: async () => {
      setClientId('');
      setClientSecret('');
      setConfigId('');
      await queryClient.invalidateQueries({ queryKey: keys.platforms });
      toast.success(`Zugangsdaten für ${label} wurden gespeichert.`);
      onDone();
    },
  });

  function submit(e: FormEvent) {
    e.preventDefault();
    if (complete) save.mutate();
  }

  return (
    <form onSubmit={submit} className="flex flex-col gap-1.5 pl-[132px] max-md:pl-0" aria-label={`Zugangsdaten für ${label}`}>
      <div className="flex flex-wrap items-end gap-2.5">
        <div className="flex w-[260px] max-w-full flex-col gap-1">
          <Label htmlFor={`${id}-id`}>{idLabel}</Label>
          <Input
            id={`${id}-id`}
            value={clientId}
            onChange={(e) => setClientId(e.target.value)}
            autoComplete="off"
            spellCheck={false}
            maxLength={512}
            className="font-mono text-xs"
            required
          />
        </div>
        <div className="flex w-[260px] max-w-full flex-col gap-1">
          <Label htmlFor={`${id}-secret`}>{secretLabel}</Label>
          <Input
            id={`${id}-secret`}
            type="password"
            value={clientSecret}
            onChange={(e) => setClientSecret(e.target.value)}
            autoComplete="new-password"
            spellCheck={false}
            maxLength={512}
            className="font-mono text-xs"
            required
          />
        </div>
        {withConfig && (
          <div className="flex w-[260px] max-w-full flex-col gap-1">
            <Label htmlFor={`${id}-config`}>{configLabel}</Label>
            <Input
              id={`${id}-config`}
              value={configId}
              onChange={(e) => setConfigId(e.target.value)}
              autoComplete="off"
              spellCheck={false}
              maxLength={512}
              className="font-mono text-xs"
              required
            />
          </div>
        )}
        <Button type="submit" variant="primary" disabled={!complete || save.isPending}>
          {save.isPending && <Spinner />}
          Speichern
        </Button>
        {onCancel && (
          <Button
            onClick={() => {
              save.reset();
              onCancel();
            }}
          >
            Abbrechen
          </Button>
        )}
      </div>
      <InlineError error={save.error} />
    </form>
  );
}

function KeyValue({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-muted">{label}</dt>
      <dd className="m-0 min-w-0">{children}</dd>
    </>
  );
}

function tokenText(channel: Channel): { text: string; className?: string } {
  if (!channel.token_expires_at) return { text: 'ohne Ablaufdatum' };
  const ms = new Date(channel.token_expires_at).getTime() - Date.now();
  if (channel.status === 'expired' || ms <= 0) return { text: `abgelaufen am ${formatDateTime(channel.token_expires_at)}`, className: 'text-danger' };
  if (channel.status === 'expiring') return { text: `läuft in ${formatDistance(ms)} ab`, className: 'text-warning' };
  return { text: `gültig bis ${formatDateTime(channel.token_expires_at)}` };
}

/** Groups that have at least one role assignment covering this channel. */
function groupsWithAccess(channel: Channel, groups: Group[]): Group[] {
  return groups.filter((g) => g.assignments.some((a) => !a.channel || a.channel.id === channel.id));
}

function ChannelCard({
  channel,
  groups,
  canManage,
  connect,
}: {
  channel: Channel;
  groups: Group[] | undefined;
  canManage: boolean;
  connect: ReturnType<typeof useConnect>;
}) {
  const toast = useToast();
  const queryClient = useQueryClient();
  const [confirming, setConfirming] = useState(false);
  const status = STATUS[channel.status];
  const token = tokenText(channel);
  const needsRenewal = channel.status !== 'connected';
  const access = groups ? groupsWithAccess(channel, groups) : null;

  const disconnect = useMutation({
    mutationFn: () => api.deleteChannel(channel.id),
    onSuccess: async () => {
      setConfirming(false);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: keys.channels }),
        queryClient.invalidateQueries({ queryKey: keys.groups }),
        queryClient.invalidateQueries({ queryKey: keys.users }),
      ]);
      toast.success(`${channel.display_name} wurde getrennt.`);
    },
  });

  return (
    <section
      aria-label={`${PLATFORM_LABEL[channel.platform]}: ${channel.display_name}`}
      className={cn(
        'flex flex-col rounded-md border bg-surface',
        channel.status === 'expiring' ? 'border-warning' : channel.status === 'expired' ? 'border-danger' : 'border-line',
      )}
    >
      <div className="flex min-w-0 items-center gap-2.5 px-3.5 py-3">
        <PlatformDot platform={channel.platform} label={false} />
        <h2 className="truncate text-title font-semibold" title={channel.display_name}>
          {channel.display_name}
        </h2>
        <Badge tone={status.tone} className="ml-auto">
          {status.label}
        </Badge>
      </div>
      <div className="flex flex-1 flex-col gap-3.5 border-t border-line p-3.5">
        <dl className="m-0 grid grid-cols-[110px_minmax(0,1fr)] gap-x-3 gap-y-1.5 text-ui">
          <KeyValue label="Plattform">{PLATFORM_LABEL[channel.platform]}</KeyValue>
          <KeyValue label="Konto">
            <span className="block truncate font-mono text-xs" title={channel.external_id}>
              {channel.external_id}
            </span>
          </KeyValue>
          <KeyValue label="Token">
            <span className={token.className}>{token.text}</span>
          </KeyValue>
          <KeyValue label="Verbunden von">
            {channel.connected_by ? channel.connected_by.name : 'unbekannt'}, {formatDate(channel.connected_at)}
          </KeyValue>
        </dl>

        <div className="flex flex-col gap-1.5">
          <span className="text-ui font-semibold">Berechtigungen</span>
          {channel.scopes.length ? (
            <div className="flex flex-wrap gap-1.5">
              {channel.scopes.map((s) => (
                <Chip key={s} className="font-mono text-micro">
                  {s}
                </Chip>
              ))}
            </div>
          ) : (
            <span className="text-xs text-muted">keine Scopes gemeldet</span>
          )}
        </div>

        {access && (
          <div className="flex flex-col gap-1.5">
            <span className="text-ui font-semibold">Zugriff</span>
            {access.length ? (
              <div className="flex flex-wrap gap-1.5">
                {access.map((g) => (
                  <Chip key={g.id}>{g.name}</Chip>
                ))}
              </div>
            ) : (
              <span className="text-xs text-muted">Keine Gruppe hat Rechte auf diesen Kanal.</span>
            )}
          </div>
        )}

        {canManage && (
          <div className="mt-auto flex items-center gap-2 pt-1">
            <Button
              variant={needsRenewal ? 'primary' : 'default'}
              disabled={connect.isPending}
              onClick={() => connect.mutate(channel.platform)}
            >
              {connect.isPending && connect.variables === channel.platform && <Spinner />}
              {needsRenewal ? 'Jetzt erneuern' : 'Neu verbinden'}
            </Button>
            <Button variant="danger" onClick={() => setConfirming(true)}>
              Trennen
            </Button>
          </div>
        )}
      </div>

      <ConfirmDialog
        open={confirming}
        onOpenChange={(next) => {
          setConfirming(next);
          if (!next) disconnect.reset();
        }}
        title="Kanal trennen?"
        confirmLabel="Kanal trennen"
        danger
        pending={disconnect.isPending}
        error={disconnect.error}
        onConfirm={() => disconnect.mutate()}
        description={
          <>
            <b>{channel.display_name}</b> ({PLATFORM_LABEL[channel.platform]}) wird vom Hub getrennt. Die gespeicherten Tokens werden entfernt; zum
            Veröffentlichen muss das Konto danach neu verbunden werden.
          </>
        }
      />
    </section>
  );
}
