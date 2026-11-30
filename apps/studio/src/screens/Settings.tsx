import { RelativeTime } from '@fanout/ui/components/time';
import { Chip } from '@fanout/ui/components/chip';
import { ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Card, CardBody, CardHeader, CardRow } from '@fanout/ui/components/card';
import { Field, Input, Textarea } from '@fanout/ui/components/input';
import { EmptyState, Segmented } from '@fanout/ui/components/misc';
import { cn } from '@fanout/ui/cn';
import { useNavigationGuard } from '@fanout/ui/navigation-guard';
import { useMutation, useQuery } from '@tanstack/react-query';
import { Download, FileText, Hash, LogOut, Moon, Pencil, Plus, RefreshCw, Server, Sun, Trash2 } from 'lucide-react';
import { useId, useRef, useState } from 'react';
import { Main, Sidebar } from '../components/Shell';
import { ChannelLabel, KeyValue, NavRow, PanelHeader } from '../components/ui';
import { useConfirm } from '@fanout/ui/components/confirm';
import { hub, type Template } from '../lib/hub';
import { canAnywhere, PERMISSION_GROUPS, PERMISSION_LABELS, type Permission } from '../lib/permissions';
import { keys, queryClient } from '../lib/query';
import { LEAVE_MESSAGE, useRouter, type SettingsSection } from '../lib/router';
import { useSession } from '../lib/session';
import { useSignOut } from '../lib/signOut';
import { useTheme } from '../lib/theme';
import { useToast } from '@fanout/ui/components/toast';
import { useUpdater } from '../lib/updater';
import { BrandVoiceSettings } from './composer/ai/BrandVoiceSettings';
import { MediaSettingsSection } from './MediaSettings';
import { ClaudeSection } from './settings/Claude';
import { TokensSection } from './settings/Tokens';

const SECTIONS: { id: SettingsSection; label: string }[] = [
  { id: 'account', label: 'Konto & Hub' },
  { id: 'appearance', label: 'Darstellung' },
  { id: 'media', label: 'Medien & lokale KI' },
  { id: 'templates', label: 'Text-Vorlagen' },
  { id: 'hashtags', label: 'Hashtag-Sets' },
  { id: 'claude', label: 'Claude verbinden' },
  { id: 'tokens', label: 'Zugänge' },
];

function credentialStore(): string {
  const ua = navigator.userAgent;
  if (ua.includes('Windows')) return 'Windows-Anmeldeinformationsverwaltung';
  if (ua.includes('Mac')) return 'macOS-Schlüsselbund';
  return 'Secret Service des Systems (Schlüsselbund)';
}

export function Settings({ section, create = false }: { section: SettingsSection; create?: boolean }) {
  const { navigate } = useRouter();
  const templates = useQuery({ queryKey: keys.templates, queryFn: hub.templates });
  const count = (kind: Template['kind']) => templates.data?.filter((t) => t.kind === kind).length;

  return (
    <>
      <Sidebar collapseKey="settings" label="Einstellungsbereiche">
        <PanelHeader title="Einstellungen" />
        <nav aria-label="Einstellungen" className="flex flex-col gap-0.5 px-2">
          {SECTIONS.map((s) => (
            <NavRow
              key={s.id}
              active={section === s.id}
              onClick={() => void navigate({ name: 'settings', section: s.id })}
              count={s.id === 'templates' ? count('text') : s.id === 'hashtags' ? count('hashtags') : undefined}
            >
              {s.label}
            </NavRow>
          ))}
        </nav>
      </Sidebar>
      <Main label="Einstellungen">
        <div className="flex max-w-[860px] flex-col gap-4">
          <h1 className="text-xl font-semibold">{SECTIONS.find((s) => s.id === section)?.label}</h1>
          {section === 'account' && <AccountSection />}
          {section === 'appearance' && <AppearanceSection />}
          {section === 'media' && (
            <>
              <MediaSettingsSection />
              <BrandVoiceSettings />
            </>
          )}
          {section === 'templates' && <TemplateManager key={`text-${create}`} kind="text" create={create} />}
          {section === 'hashtags' && <TemplateManager key={`hashtags-${create}`} kind="hashtags" create={create} />}
          {section === 'claude' && <ClaudeSection />}
          {section === 'tokens' && <TokensSection />}
        </div>
      </Main>
    </>
  );
}

function AccountSection() {
  const { hubUrl, me, online, logout } = useSession();
  const { signOut, switchHub } = useSignOut(logout);
  const channels = useQuery({ queryKey: keys.channels, queryFn: hub.channels });
  const granted = new Set(me.permissions);

  const extraByChannel = (channels.data ?? [])
    .map((c) => ({ channel: c, extra: (me.channel_permissions[c.id] ?? []).filter((p) => !granted.has(p)) }))
    .filter((x) => x.extra.length > 0);


  return (
    <>
      <Card>
        <CardHeader title="Verbindung" actions={<Badge tone={online ? 'success' : 'danger'}>{online ? 'Verbunden' : 'Nicht erreichbar'}</Badge>} />
        <CardBody className="flex flex-col gap-3.5">
          <KeyValue
            labelWidth={140}
            items={[
              ['Hub', <span className="font-mono">{hubUrl}</span>],
              ['Angemeldet als', `${me.name} · ${me.email}`],
              [
                'Kanäle',
                channels.isPending ? (
                  'lädt…'
                ) : channels.data && channels.data.length > 0 ? (
                  <span className="flex flex-wrap gap-x-3 gap-y-1">
                    {channels.data.map((c) => (
                      <span key={c.id} className="flex items-center gap-1.5">
                        <ChannelLabel channel={c} className="text-ui" />
                        {c.status !== 'connected' && <Badge tone={c.status === 'expired' ? 'danger' : 'warning'}>{c.status === 'expired' ? 'abgelaufen' : 'läuft ab'}</Badge>}
                      </span>
                    ))}
                  </span>
                ) : (
                  <span className="text-muted">keine</span>
                ),
              ],
              ['Zugang gespeichert', `in der ${credentialStore()}`],
            ]}
          />
          <div className="flex gap-2">
            <Button onClick={() => void switchHub()}>
              <Server />
              Anderen Hub verbinden
            </Button>
            <Button variant="danger" onClick={() => void signOut()}>
              <LogOut />
              Abmelden
            </Button>
          </div>
        </CardBody>
      </Card>

      <Card>
        <CardHeader title="Berechtigungen" meta="von den Rollen im Hub; Änderungen nur im Admin-Bereich" />
        {PERMISSION_GROUPS.map((group) => {
          const has = group.keys.filter((k) => granted.has(k));
          return (
            <CardRow key={group.label} className="items-start">
              <span className="w-[120px] shrink-0 text-xs font-semibold">{group.label}</span>
              <span className="flex flex-wrap gap-1.5">
                {has.length === 0 ? (
                  <span className="text-xs text-muted">keine</span>
                ) : (
                  has.map((k) => (
                    <Chip key={k} title={k}>
                      {PERMISSION_LABELS[k]}
                    </Chip>
                  ))
                )}
              </span>
            </CardRow>
          );
        })}
        {extraByChannel.map(({ channel, extra }) => (
          <CardRow key={channel.id} className="items-start">
            <span className="w-[120px] shrink-0 text-xs">
              <ChannelLabel channel={channel} bold />
            </span>
            <span className="flex flex-wrap gap-1.5">
              {extra.map((k) => (
                <Chip key={k} title={k}>
                  {PERMISSION_LABELS[k as Permission] ?? k}
                </Chip>
              ))}
              <span className="self-center text-micro text-muted">nur auf diesem Kanal</span>
            </span>
          </CardRow>
        ))}
      </Card>

      <AboutCard />
    </>
  );
}

function AboutCard() {
  const { currentVersion, status, checkNow, install } = useUpdater();
  const checking = status.kind === 'checking';
  const busy = status.kind === 'downloading' || status.kind === 'installing';

  const state =
    status.kind === 'checking' ? (
      <span className="text-muted">Suche nach Updates…</span>
    ) : status.kind === 'up-to-date' ? (
      <span className="text-muted">Aktuell · geprüft <RelativeTime value={status.checkedAt} /></span>
    ) : status.kind === 'available' ? (
      <span className="flex items-center gap-2">
        <Badge tone="accent">Version {status.version} verfügbar</Badge>
      </span>
    ) : status.kind === 'downloading' ? (
      <span className="text-muted">Version {status.version} wird geladen…</span>
    ) : status.kind === 'installing' ? (
      <span className="text-muted">Version {status.version} wird installiert…</span>
    ) : status.kind === 'error' ? (
      <span className="text-danger">Suche fehlgeschlagen: {status.message}</span>
    ) : (
      <span className="text-muted">Automatische Suche beim Start und alle 6 Stunden</span>
    );

  return (
    <Card>
      <CardHeader title="Über Fanout Studio" />
      <CardBody className="flex flex-col gap-3.5">
        <KeyValue
          labelWidth={140}
          items={[
            ['Version', <span className="font-mono">{currentVersion ?? '–'}</span>],
            ['Updates', state],
          ]}
        />
        <div className="flex gap-2">
          <Button onClick={() => void checkNow(true)} disabled={checking || busy}>
            {checking ? <Spinner /> : <RefreshCw />}
            Nach Updates suchen
          </Button>
          {status.kind === 'available' && (
            <Button variant="primary" onClick={() => void install()}>
              <Download />
              Jetzt aktualisieren
            </Button>
          )}
        </div>
      </CardBody>
    </Card>
  );
}

function AppearanceSection() {
  const [theme, setTheme] = useTheme();
  return (
    <Card>
      <CardHeader title="Darstellung" />
      <CardBody className="flex flex-col gap-4">
        <div className="flex flex-col gap-1.5">
          <span className="text-ui font-semibold">Modus</span>
          <Segmented
            name="theme"
            label="Modus"
            value={theme}
            onChange={setTheme}
            options={[
              {
                value: 'light',
                label: (
                  <>
                    <Sun aria-hidden="true" className="size-3.5" />
                    Hell
                  </>
                ),
              },
              {
                value: 'dark',
                label: (
                  <>
                    <Moon aria-hidden="true" className="size-3.5" />
                    Dunkel
                  </>
                ),
              },
            ]}
          />
          <span className="text-xs text-muted">Wird auf diesem Gerät gespeichert.</span>
        </div>
      </CardBody>
    </Card>
  );
}

type Editing = { id: string | null; name: string; body: string };

function TemplateManager({ kind, create }: { kind: Template['kind']; create: boolean }) {
  const { me } = useSession();
  const { toast, fail } = useToast();
  const confirm = useConfirm();
  const templates = useQuery({ queryKey: keys.templates, queryFn: hub.templates });
  const canWrite = canAnywhere(me, 'post.create');
  const [editing, setEditingRaw] = useState<Editing | null>(() => (create && canWrite ? { id: null, name: '', body: '' } : null));
  const ids = { name: useId(), body: useId() };
  const list = (templates.data ?? []).filter((t) => t.kind === kind).sort((a, b) => a.name.localeCompare(b.name, 'de'));
  const noun = kind === 'text' ? 'Vorlage' : 'Hashtag-Set';

  // An open form with changes is protected like an unsaved post: leaving the screen asks first …
  const original = editing?.id ? list.find((t) => t.id === editing.id) : undefined;
  const dirty = !!editing && (editing.id ? !!original && (editing.name !== original.name || editing.body !== original.body) : !!(editing.name.trim() || editing.body.trim()));
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;
  useNavigationGuard(dirty, LEAVE_MESSAGE);

  // … and so does switching to another template or a new one.
  const setEditing = async (next: Editing | null) => {
    if (dirtyRef.current && next?.id !== editing?.id) {
      const ok = await confirm({
        title: 'Änderungen verwerfen?',
        description: `Die ${noun} „${editing?.name.trim() || 'ohne Namen'}“ hat ungespeicherte Änderungen.`,
        confirmLabel: 'Verwerfen',
        cancelLabel: 'Weiter bearbeiten',
        danger: true,
      });
      if (!ok) return;
    }
    setEditingRaw(next);
  };

  const saveTpl = useMutation({
    mutationFn: (e: Editing) =>
      e.id ? hub.updateTemplate(e.id, { name: e.name.trim(), body: e.body }) : hub.createTemplate({ kind, name: e.name.trim(), body: e.body }),
    onSuccess: (t, e) => {
      void queryClient.invalidateQueries({ queryKey: keys.templates });
      dirtyRef.current = false;
      setEditingRaw(null);
      toast({ tone: 'success', title: e.id ? `${noun} gespeichert` : `${noun} angelegt`, description: t.name });
    },
    onError: (err) => fail(`${noun} konnte nicht gespeichert werden`, err),
  });

  const remove = async (t: Template) => {
    const ok = await confirm({ title: `„${t.name}“ löschen?`, description: `${noun} wird für alle im Hub gelöscht.`, confirmLabel: 'Löschen', danger: true });
    if (!ok) return;
    try {
      await hub.deleteTemplate(t.id);
      void queryClient.invalidateQueries({ queryKey: keys.templates });
      toast({ tone: 'success', title: `${noun} gelöscht` });
    } catch (err) {
      fail('Löschen fehlgeschlagen', err);
    }
  };

  const form = (e: Editing) => (
    <form
      className="flex flex-col gap-3 border-t border-line p-3.5"
      onSubmit={(ev) => {
        ev.preventDefault();
        if (e.name.trim() && e.body.trim()) saveTpl.mutate(e);
      }}
    >
      <Field label="Name" htmlFor={ids.name}>
        <Input id={ids.name} autoFocus value={e.name} onChange={(ev) => setEditingRaw({ ...e, name: ev.target.value })} />
      </Field>
      <Field
        label={kind === 'text' ? 'Text' : 'Hashtags'}
        htmlFor={ids.body}
        help={kind === 'hashtags' ? 'Durch Leerzeichen getrennt, z. B. #winterdrop #behindthescenes' : 'Wird im Composer in die Beschreibung eingefügt.'}
      >
        <Textarea id={ids.body} rows={kind === 'text' ? 6 : 3} className={cn(kind === 'hashtags' && 'font-mono')} value={e.body} onChange={(ev) => setEditingRaw({ ...e, body: ev.target.value })} />
      </Field>
      <div className="flex justify-end gap-2">
        <Button onClick={() => void setEditing(null)}>Abbrechen</Button>
        <Button type="submit" variant="primary" disabled={!e.name.trim() || !e.body.trim() || saveTpl.isPending}>
          {saveTpl.isPending && <Spinner />}
          Speichern
        </Button>
      </div>
    </form>
  );

  return (
    <Card>
      <CardHeader
        title={kind === 'text' ? 'Text-Vorlagen' : 'Hashtag-Sets'}
        meta={kind === 'text' ? 'Bausteine für Beschreibungen, im Composer unter „Vorlage einfügen“' : 'im Composer per Klick ein- und ausschalten'}
        actions={
          canWrite &&
          editing?.id !== null && (
            <Button onClick={() => void setEditing({ id: null, name: '', body: '' })}>
              <Plus />
              {kind === 'text' ? 'Neue Vorlage' : 'Neues Set'}
            </Button>
          )
        }
      />
      {editing && editing.id === null && form(editing)}
      {templates.isPending ? (
        <LoadingState className="border-t border-line" />
      ) : templates.isError ? (
        <ErrorState error={templates.error} onRetry={() => void templates.refetch()} className="border-t border-line" />
      ) : list.length === 0 && !editing ? (
        <div className="border-t border-line">
          <EmptyState
            icon={kind === 'text' ? <FileText /> : <Hash />}
            title={kind === 'text' ? 'Noch keine Vorlagen' : 'Noch keine Hashtag-Sets'}
            description={canWrite ? 'Lege die erste an – sie steht dann allen im Team zur Verfügung.' : 'Dir fehlt die Berechtigung, Vorlagen anzulegen.'}
          />
        </div>
      ) : (
        list.map((t) =>
          editing?.id === t.id ? (
            <div key={t.id}>{form(editing)}</div>
          ) : (
            <CardRow key={t.id} className="items-start">
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <span className="font-semibold">{t.name}</span>
                <p className={cn('line-clamp-3 text-xs whitespace-pre-line text-muted', kind === 'hashtags' && 'font-mono')}>{t.body}</p>
                <span className="text-micro text-muted">geändert <RelativeTime value={t.updated_at} /></span>
              </div>
              {canWrite && (
                <div className="flex shrink-0 gap-1">
                  <Button variant="ghost" size="icon" aria-label={`${t.name} bearbeiten`} onClick={() => void setEditing({ id: t.id, name: t.name, body: t.body })}>
                    <Pencil />
                  </Button>
                  <Button variant="danger" size="icon" aria-label={`${t.name} löschen`} onClick={() => void remove(t)}>
                    <Trash2 />
                  </Button>
                </div>
              )}
            </CardRow>
          ),
        )
      )}
    </Card>
  );
}
