import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Card, CardHeader, CardRow } from '@fanout/ui/components/card';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { useConfirm } from '@fanout/ui/components/confirm';
import { CopyButton } from '@fanout/ui/components/copy';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Input } from '@fanout/ui/components/input';
import { EmptyState } from '@fanout/ui/components/misc';
import { Notice } from '@fanout/ui/components/notice';
import { RadioGroup } from '@fanout/ui/components/radio-group';
import { Select } from '@fanout/ui/components/select';
import { ErrorState, LoadingState, Spinner } from '@fanout/ui/components/state';
import { RelativeTime } from '@fanout/ui/components/time';
import { useToast } from '@fanout/ui/components/toast';
import { useMutation, useQuery } from '@tanstack/react-query';
import { Bot, KeyRound, Plus, Trash2, User } from 'lucide-react';
import { useId, useMemo, useState } from 'react';
import { agentKeys, agents, type ApiToken, type TokenKind } from '../../lib/agents';
import { PERMISSION_GROUPS, PERMISSION_LABELS, type Permission } from '../../lib/permissions';
import { queryClient } from '../../lib/query';
import { useSession } from '../../lib/session';

type Expiry = '30' | '90' | '365' | 'never';

/** Settings → "Zugänge": personal tokens and Claude connections (list, create, revoke). */
export function TokensSection() {
  const confirm = useConfirm();
  const { toast } = useToast();
  const tokens = useQuery({ queryKey: agentKeys.tokens, queryFn: agents.tokens });
  const [creating, setCreating] = useState(false);

  const revoke = (t: ApiToken) =>
    confirm({
      title: `„${t.name}“ trennen?`,
      description: t.oauth_client
        ? 'Die Verbindung mit Claude endet sofort. Neu verbinden geht jederzeit über den Konnektor.'
        : 'Das Token funktioniert sofort nicht mehr. Programme, die es nutzen, müssen ein neues bekommen.',
      confirmLabel: 'Trennen',
      danger: true,
      onConfirm: async () => {
        await agents.revokeToken(t.id);
        void queryClient.invalidateQueries({ queryKey: agentKeys.tokens });
        toast({ tone: 'success', title: 'Zugang getrennt', description: t.name });
      },
    });

  return (
    <Card>
      <CardHeader
        title="Zugänge"
        meta="Tokens für die Fanout-CLI und Skripte, Verbindungen mit Claude"
        actions={
          <Button onClick={() => setCreating(true)}>
            <Plus />
            Neues Token
          </Button>
        }
      />
      {tokens.isPending ? (
        <LoadingState className="border-t border-line" />
      ) : tokens.isError ? (
        <ErrorState error={tokens.error} onRetry={() => void tokens.refetch()} className="border-t border-line" />
      ) : tokens.data.length === 0 ? (
        <div className="border-t border-line">
          <EmptyState icon={<KeyRound />} title="Noch keine Zugänge" description="Lege ein Token an oder verbinde Claude über den Konnektor." />
        </div>
      ) : (
        tokens.data.map((t) => (
          <CardRow key={t.id} className="items-start">
            <span className="mt-0.5 text-muted [&_svg]:size-4" aria-hidden="true">
              {t.kind === 'agent' ? <Bot /> : <User />}
            </span>
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <span className="flex flex-wrap items-center gap-2">
                <span className="font-semibold">{t.name}</span>
                <Badge tone={t.kind === 'agent' ? 'accent' : 'muted'} title={t.kind === 'agent' ? 'Riskante Aktionen brauchen eine Freigabe' : 'Handelt wie du selbst'}>
                  {t.kind === 'agent' ? 'Agent' : 'Persönlich'}
                </Badge>
                {t.oauth_client && <Badge>Verbindung: {t.oauth_client}</Badge>}
              </span>
              <span className="text-xs text-muted">
                {t.scopes ? `${t.scopes.length} Berechtigungen` : 'alle deine Berechtigungen'} · angelegt <RelativeTime value={t.created_at} /> ·{' '}
                {t.last_used_at ? (
                  <>
                    zuletzt genutzt <RelativeTime value={t.last_used_at} />
                  </>
                ) : (
                  'noch nie genutzt'
                )}
                {t.expires_at && (
                  <>
                    {' '}
                    · läuft ab <RelativeTime value={t.expires_at} />
                  </>
                )}
              </span>
            </div>
            <Button variant="danger" size="icon" aria-label={`${t.name} trennen`} title="Trennen" onClick={() => void revoke(t)}>
              <Trash2 />
            </Button>
          </CardRow>
        ))
      )}
      {creating && <CreateTokenDialog onClose={() => setCreating(false)} />}
    </Card>
  );
}

function CreateTokenDialog({ onClose }: { onClose: () => void }) {
  const { me, hubUrl } = useSession();
  const ids = { name: useId(), expiry: useId(), kind: useId() };
  const [name, setName] = useState('Claude (Fanout-CLI)');
  const [kind, setKind] = useState<TokenKind>('agent');
  const [expiry, setExpiry] = useState<Expiry>('90');
  const held = useMemo(() => {
    const all = new Set<string>(me.permissions);
    Object.values(me.channel_permissions).forEach((ps) => ps.forEach((p) => all.add(p)));
    return all;
  }, [me]);
  const [limit, setLimit] = useState(false);
  const [scopes, setScopes] = useState<Set<string>>(() => new Set(['post.view', 'post.create', 'post.submit', 'channel.view', 'analytics.view', 'asset.view'].filter((p) => held.has(p))));
  const [created, setCreated] = useState<string | null>(null);

  const create = useMutation({
    mutationFn: () =>
      agents.createToken({
        name: name.trim(),
        kind,
        scopes: limit ? [...scopes] : undefined,
        expires_at: expiry === 'never' ? undefined : new Date(Date.now() + Number(expiry) * 86_400_000).toISOString(),
      }),
    onSuccess: (t) => {
      setCreated(t.token);
      void queryClient.invalidateQueries({ queryKey: agentKeys.tokens });
    },
  });

  const toggle = (p: string, on: boolean) =>
    setScopes((prev) => {
      const next = new Set(prev);
      if (on) next.add(p);
      else next.delete(p);
      return next;
    });

  if (created) {
    return (
      <Dialog
        open
        onOpenChange={(o) => !o && onClose()}
        title="Token angelegt"
        description="Jetzt kopieren – es wird nur dieses eine Mal angezeigt."
        footer={<Button variant="primary" onClick={onClose}>Fertig</Button>}
      >
        <div className="flex flex-col gap-3">
          <div className="flex items-center gap-1 rounded-sm border border-line bg-surface-sunken py-1 pr-1 pl-2.5">
            <code className="min-w-0 flex-1 font-mono text-xs break-all">{created}</code>
            <CopyButton value={created} label="Token kopieren" />
          </div>
          <Notice tone="info" title="In der Fanout-CLI verwenden">
            <code className="font-mono text-xs">fanout login {hubUrl} --token</code> ausführen und das Token einfügen. Es wird im Schlüsselbund des
            Systems gespeichert.
          </Notice>
        </div>
      </Dialog>
    );
  }

  const valid = name.trim().length > 0 && (!limit || scopes.size > 0);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title="Neues Token"
      className="w-[560px]"
      footer={
        <>
          <Button onClick={onClose}>Abbrechen</Button>
          <Button variant="primary" disabled={!valid || create.isPending} onClick={() => create.mutate()}>
            {create.isPending && <Spinner />}
            Anlegen
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label="Name" htmlFor={ids.name} help="Woran du es später erkennst, z. B. „Claude Desktop Laptop“.">
          <Input id={ids.name} value={name} maxLength={100} onChange={(e) => setName(e.target.value)} />
        </Field>
        <div className="flex flex-col gap-1.5">
          <span id={ids.kind} className="text-ui font-semibold">
            Art
          </span>
          <RadioGroup
            aria-labelledby={ids.kind}
            orientation="vertical"
            value={kind}
            onChange={setKind}
            options={[
              { value: 'agent', label: 'Agent (für Claude)', description: 'Freigeben, Planen, Veröffentlichen und Löschen werden zu Vorschlägen.' },
              { value: 'human', label: 'Persönlich', description: 'Handelt wie du selbst – nur für eigene Skripte.' },
            ]}
          />
        </div>
        <Field label="Gültig" htmlFor={ids.expiry}>
          <Select
            id={ids.expiry}
            value={expiry}
            onChange={setExpiry}
            options={[
              { value: '30', label: '30 Tage' },
              { value: '90', label: '90 Tage' },
              { value: '365', label: '1 Jahr' },
              { value: 'never', label: 'Unbegrenzt' },
            ]}
          />
        </Field>
        <div className="flex flex-col gap-2">
          <label className="flex cursor-pointer items-center gap-2 text-ui">
            <Checkbox checked={limit} onCheckedChange={(v) => setLimit(v === true)} />
            Berechtigungen einschränken
          </label>
          {limit && (
            <div className="flex flex-col gap-2 rounded-sm border border-line p-2.5">
              {PERMISSION_GROUPS.map((g) => {
                const keys = g.keys.filter((k) => held.has(k));
                if (keys.length === 0) return null;
                return (
                  <div key={g.label} className="flex flex-col gap-1">
                    <span className="text-xs font-semibold text-muted">{g.label}</span>
                    <div className="grid grid-cols-2 gap-x-3 gap-y-1">
                      {keys.map((k: Permission) => (
                        <label key={k} className="flex cursor-pointer items-center gap-2 text-xs" title={k}>
                          <Checkbox checked={scopes.has(k)} onCheckedChange={(v) => toggle(k, v === true)} />
                          {PERMISSION_LABELS[k]}
                        </label>
                      ))}
                    </div>
                  </div>
                );
              })}
              {scopes.size === 0 && <span className="text-xs text-danger">Mindestens eine Berechtigung auswählen.</span>}
            </div>
          )}
        </div>
        {create.isError && (
          <Notice tone="danger" role="alert">
            {create.error instanceof Error ? create.error.message : 'Anlegen fehlgeschlagen.'}
          </Notice>
        )}
      </div>
    </Dialog>
  );
}
