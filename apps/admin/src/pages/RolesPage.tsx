import { Button } from '@fanout/ui/components/button';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { ConfirmDialog } from '@fanout/ui/components/confirm';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Input, NativeSelect } from '@fanout/ui/components/input';
import { Notice } from '@fanout/ui/components/notice';
import { EmptyState, ErrorState, InlineError, LoadingState, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { plural } from '@fanout/ui/format';
import { useNavigationGuard } from '@fanout/ui/navigation-guard';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Pencil, Plus, ShieldCheck, Trash2 } from 'lucide-react';
import { type CSSProperties, type FormEvent, useEffect, useId, useMemo, useState } from 'react';
import { api, errorMessage, keys, type PermissionDef, type Role } from '../api';
import { PERM, useCan } from '../auth';
import { Page } from '../components/AppShell';
import { PageHeader, PermissionName, RoleBadge } from '../components/common';

const BUILTIN_ORDER = ['admin', 'publisher', 'editor', 'analyst', 'viewer'];

function sortRoles(roles: Role[]): Role[] {
  return [...roles].sort((a, b) => {
    const ia = BUILTIN_ORDER.indexOf(a.key);
    const ib = BUILTIN_ORDER.indexOf(b.key);
    if (ia !== -1 || ib !== -1) return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
    return a.name.localeCompare(b.name, 'de');
  });
}

function sameSet(a: string[], b: string[]) {
  if (a.length !== b.length) return false;
  const s = new Set(a);
  return b.every((x) => s.has(x));
}

export function RolesPage() {
  const can = useCan();
  const canManage = can(PERM.roleManage);
  const toast = useToast();
  const queryClient = useQueryClient();
  const permissions = useQuery({ queryKey: keys.permissions, queryFn: api.permissions, staleTime: Infinity });
  const roles = useQuery({ queryKey: keys.roles, queryFn: api.roles });

  const [draft, setDraft] = useState<Record<string, string[]>>({});
  const [saveErrors, setSaveErrors] = useState<string[]>([]);
  const [creating, setCreating] = useState(false);
  const [renaming, setRenaming] = useState<Role | null>(null);
  const [deleting, setDeleting] = useState<Role | null>(null);

  const ordered = useMemo(() => sortRoles(roles.data ?? []), [roles.data]);
  const changed = ordered.filter((r) => draft[r.id] && !sameSet(draft[r.id] ?? [], r.permissions));
  const dirty = changed.length > 0;

  useNavigationGuard(dirty, {
    title: 'Ungespeicherte Rechte',
    description: `${plural(changed.length, 'Rolle hat', 'Rollen haben')} geänderte Rechte, die noch nicht gespeichert sind. Verwerfen und die Seite verlassen?`,
  });

  // Permission rows grouped by their `group`, in the order the Hub returns them.
  const groups = useMemo(() => {
    const byGroup = new Map<string, PermissionDef[]>();
    for (const p of permissions.data ?? []) byGroup.set(p.group, [...(byGroup.get(p.group) ?? []), p]);
    return [...byGroup].map(([group, items]) => ({ group, items }));
  }, [permissions.data]);

  function current(role: Role): string[] {
    return draft[role.id] ?? role.permissions;
  }

  function toggle(role: Role, key: string, on: boolean) {
    setDraft((d) => {
      const base = d[role.id] ?? role.permissions;
      const next = on ? [...base.filter((k) => k !== key), key] : base.filter((k) => k !== key);
      return { ...d, [role.id]: next };
    });
  }

  const save = useMutation({
    mutationFn: async () => {
      const results = await Promise.allSettled(changed.map((r) => api.updateRole(r.id, { permissions: current(r) })));
      const failed: string[] = [];
      const succeeded: string[] = [];
      results.forEach((res, i) => {
        const role = changed[i];
        if (!role) return;
        if (res.status === 'fulfilled') succeeded.push(role.id);
        else failed.push(`${role.name}: ${errorMessage(res.reason)}`);
      });
      return { succeeded, failed };
    },
    onSuccess: async ({ succeeded, failed }) => {
      setDraft((d) => {
        const next = { ...d };
        for (const id of succeeded) delete next[id];
        return next;
      });
      setSaveErrors(failed);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: keys.roles }),
        queryClient.invalidateQueries({ queryKey: keys.me }),
      ]);
      if (succeeded.length) toast.success(`${plural(succeeded.length, 'Rolle', 'Rollen')} gespeichert.`);
    },
  });

  const remove = useMutation({
    mutationFn: (role: Role) => api.deleteRole(role.id),
    onSuccess: async (_, role) => {
      setDeleting(null);
      setDraft((d) => {
        const next = { ...d };
        delete next[role.id];
        return next;
      });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: keys.roles }),
        queryClient.invalidateQueries({ queryKey: keys.users }),
        queryClient.invalidateQueries({ queryKey: keys.groups }),
      ]);
      toast.success(`Rolle ${role.name} gelöscht.`);
    },
  });

  const columns: CSSProperties = { gridTemplateColumns: `minmax(280px, 1fr) repeat(${ordered.length}, 112px)` };
  const minWidth = 280 + ordered.length * 112;

  return (
    <Page className="gap-3.5">
      <PageHeader
        title="Rollen & Rechte"
        description="Rollen bündeln Rechte. Sie werden Gruppen oder einzelnen Benutzern zugewiesen – global oder nur für bestimmte Kanäle."
        actions={
          canManage && (
            <Button variant="primary" onClick={() => setCreating(true)}>
              <Plus aria-hidden="true" />
              Rolle anlegen
            </Button>
          )
        }
      />

      {!canManage && (
        <Notice>
          Nur lesbar – zum Bearbeiten fehlt dir das Recht <PermissionName permission={PERM.roleManage} />.
        </Notice>
      )}
      {saveErrors.length > 0 && (
        <Notice tone="danger" role="alert" title="Nicht alle Rollen wurden gespeichert:" onDismiss={() => setSaveErrors([])}>
          <ul className="list-disc pl-4">
            {saveErrors.map((e) => (
              <li key={e}>{e}</li>
            ))}
          </ul>
        </Notice>
      )}
      <InlineError error={save.error} />

      {canManage && dirty && (
        <div
          role="status"
          className="sticky top-0 z-20 flex flex-wrap items-center gap-3 rounded-md border border-primary/50 bg-surface px-3.5 py-2.5 shadow-overlay"
        >
          <span className="text-ui">
            <b className="font-semibold">{plural(changed.length, 'Rolle', 'Rollen')}</b> mit ungespeicherten Änderungen – geänderte Felder sind markiert.
          </span>
          <div className="ml-auto flex items-center gap-2">
            <Button
              disabled={save.isPending}
              onClick={() => {
                setDraft({});
                setSaveErrors([]);
              }}
            >
              Änderungen verwerfen
            </Button>
            <Button variant="primary" disabled={save.isPending} onClick={() => save.mutate()}>
              {save.isPending && <Spinner />}
              Speichern
            </Button>
          </div>
        </div>
      )}

      <div className="overflow-hidden rounded-md border border-line bg-surface">
        {permissions.isPending || roles.isPending ? (
          <LoadingState label="Rollen werden geladen…" />
        ) : permissions.isError || roles.isError ? (
          <ErrorState
            error={permissions.error ?? roles.error}
            onRetry={() => {
              void permissions.refetch();
              void roles.refetch();
            }}
          />
        ) : ordered.length === 0 ? (
          <EmptyState icon={<ShieldCheck />} title="Keine Rollen" />
        ) : (
          // Scrolls in both directions inside the card, so the role header row and the permission column can stay put.
          <div className="max-h-[calc(100vh-230px)] min-h-[240px] overflow-auto">
            <div role="table" aria-label="Berechtigungsmatrix" style={{ minWidth }}>
              <div role="rowgroup" className="sticky top-0 z-10">
                <div role="row" className="grid items-end border-b border-line bg-surface text-xs" style={columns}>
                  <span role="columnheader" className="sticky left-0 z-10 self-stretch bg-surface px-3.5 pt-3 pb-2.5 text-ui font-semibold">
                    <span className="flex h-full items-end">Berechtigung</span>
                  </span>
                  {ordered.map((r) => {
                    const locked = r.key === 'admin';
                    const kind = locked ? 'Alle Rechte, fest' : r.is_builtin ? 'Standardrolle' : 'Eigene Rolle';
                    return (
                      <span role="columnheader" key={r.id} className="flex flex-col items-center gap-0.5 px-1 pt-3 pb-2.5 text-center">
                        <RoleBadge role={r} className="max-w-[104px] truncate" />
                        <span className="text-micro text-muted">{kind}</span>
                        <span className="text-micro text-muted" title="So oft ist die Rolle Gruppen oder Benutzern zugewiesen.">
                          {plural(r.assignment_count, 'Zuweisung', 'Zuweisungen')}
                        </span>
                        {canManage && !locked && (
                          <span className="flex gap-0.5">
                            <Button variant="ghost" size="icon-sm" aria-label={`Rolle ${r.name} umbenennen`} title="Umbenennen" onClick={() => setRenaming(r)}>
                              <Pencil />
                            </Button>
                            {!r.is_builtin && (
                              <Button
                                variant="ghost"
                                size="icon-sm"
                                className="text-danger hover:bg-danger-soft"
                                aria-label={`Rolle ${r.name} löschen`}
                                title="Löschen"
                                onClick={() => setDeleting(r)}
                              >
                                <Trash2 />
                              </Button>
                            )}
                          </span>
                        )}
                      </span>
                    );
                  })}
                </div>
              </div>
              {groups.map((g, gi) => (
                <div role="rowgroup" key={g.group}>
                  <div role="row" className={cn('bg-surface', gi > 0 && 'border-t border-line')}>
                    <span
                      role="cell"
                      className="sticky left-0 inline-block bg-surface px-3.5 pt-3 pb-1.5 text-micro font-semibold tracking-[0.04em] text-muted uppercase"
                    >
                      {g.group}
                    </span>
                  </div>
                  {g.items.map((p) => (
                    <div role="row" key={p.key} className="group/row grid items-center border-t border-line text-ui" style={columns}>
                      <span
                        role="rowheader"
                        title={p.key}
                        className="sticky left-0 z-[1] min-w-0 self-stretch border-r border-line bg-surface px-3.5 py-[7px] group-hover/row:bg-surface-raised"
                      >
                        {p.label}
                      </span>
                      {ordered.map((r) => {
                        const locked = r.key === 'admin';
                        const on = locked || current(r).includes(p.key);
                        const changedCell = !locked && on !== r.permissions.includes(p.key);
                        return (
                          <span role="cell" key={r.id} className="flex justify-center self-stretch py-[5px] group-hover/row:bg-surface-raised">
                            <span className={cn('grid size-6 place-items-center rounded-sm', changedCell && 'bg-accent-soft')}>
                              <Checkbox
                                checked={on}
                                disabled={locked || !canManage || save.isPending}
                                aria-label={`${r.name}: ${p.label}`}
                                onCheckedChange={(checked) => toggle(r, p.key, checked)}
                              />
                            </span>
                          </span>
                        );
                      })}
                    </div>
                  ))}
                </div>
              ))}
            </div>
          </div>
        )}
      </div>

      <p className="text-xs text-muted">
        Die Admin-Rolle hat immer alle Rechte und kann nicht geändert werden. Kanal-Beschränkungen setzt man bei der Zuweisung (Gruppe oder Benutzer).
      </p>

      {canManage && (
        <>
          <CreateRoleDialog open={creating} onClose={() => setCreating(false)} roles={ordered} />
          <RenameRoleDialog role={renaming} onClose={() => setRenaming(null)} />
          <ConfirmDialog
            open={deleting !== null}
            onOpenChange={(next) => {
              if (!next) {
                setDeleting(null);
                remove.reset();
              }
            }}
            title="Rolle löschen?"
            confirmLabel="Rolle löschen"
            danger
            pending={remove.isPending}
            error={remove.error}
            onConfirm={() => deleting && remove.mutate(deleting)}
            description={
              deleting && (
                <>
                  Die Rolle <b>{deleting.name}</b> wird gelöscht
                  {deleting.assignment_count > 0
                    ? `; ${plural(deleting.assignment_count, 'Zuweisung entfällt', 'Zuweisungen entfallen')} damit.`
                    : '.'}
                </>
              )
            }
          />
        </>
      )}
    </Page>
  );
}

function slugify(name: string): string {
  return name
    .toLowerCase()
    .replace(/ä/g, 'ae')
    .replace(/ö/g, 'oe')
    .replace(/ü/g, 'ue')
    .replace(/ß/g, 'ss')
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .slice(0, 32);
}

const KEY_PATTERN = /^[a-z][a-z0-9_]{1,31}$/;

function CreateRoleDialog({ open, onClose, roles }: { open: boolean; onClose: () => void; roles: Role[] }) {
  const id = useId();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [name, setName] = useState('');
  const [key, setKey] = useState('');
  const [keyTouched, setKeyTouched] = useState(false);
  const [copyFrom, setCopyFrom] = useState('');

  useEffect(() => {
    if (open) {
      setName('');
      setKey('');
      setKeyTouched(false);
      setCopyFrom('');
    }
  }, [open]);

  const effectiveKey = keyTouched ? key : slugify(name);
  const keyTaken = roles.some((r) => r.key === effectiveKey);
  const keyInvalid = effectiveKey.length > 0 && !KEY_PATTERN.test(effectiveKey);

  const create = useMutation({
    mutationFn: () =>
      api.createRole({
        key: effectiveKey,
        name: name.trim(),
        permissions: roles.find((r) => r.id === copyFrom)?.permissions ?? [],
      }),
    onSuccess: async (role) => {
      await queryClient.invalidateQueries({ queryKey: keys.roles });
      toast.success(`Rolle ${role.name} angelegt.`);
      onClose();
    },
  });

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!name.trim() || !effectiveKey || keyInvalid || keyTaken) return;
    create.mutate();
  }

  /** Cancel, Escape and the close button all drop a previous error. */
  function close() {
    onClose();
    create.reset();
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !next && close()}
      title="Rolle anlegen"
      description="Lege eine eigene Rolle an. Die Rechte setzt du danach in der Matrix."
      footer={
        <>
          <Button onClick={close}>Abbrechen</Button>
          <Button type="submit" form={`${id}-form`} variant="primary" disabled={!name.trim() || !effectiveKey || keyInvalid || keyTaken || create.isPending}>
            {create.isPending && <Spinner />}
            Anlegen
          </Button>
        </>
      }
    >
      <form id={`${id}-form`} onSubmit={submit} className="flex flex-col gap-4">
        <Field label="Name" htmlFor={`${id}-name`}>
          <Input id={`${id}-name`} value={name} onChange={(e) => setName(e.target.value)} placeholder="z. B. Community-Team" autoComplete="off" />
        </Field>
        <Field
          label="Schlüssel"
          hint="key"
          htmlFor={`${id}-key`}
          error={keyTaken ? 'Diesen Schlüssel gibt es schon.' : keyInvalid ? 'Nur Kleinbuchstaben, Ziffern und _, beginnend mit einem Buchstaben (2–32 Zeichen).' : undefined}
          help="Technischer Name, kann später nicht geändert werden."
        >
          <Input
            id={`${id}-key`}
            value={effectiveKey}
            onChange={(e) => {
              setKeyTouched(true);
              setKey(e.target.value);
            }}
            className="font-mono"
            autoComplete="off"
            spellCheck={false}
            aria-invalid={keyTaken || keyInvalid || undefined}
          />
        </Field>
        <Field label="Rechte übernehmen von" htmlFor={`${id}-copy`}>
          <NativeSelect id={`${id}-copy`} value={copyFrom} onChange={(e) => setCopyFrom(e.target.value)}>
            <option value="">Keine – leer beginnen</option>
            {roles
              .filter((r) => r.key !== 'admin')
              .map((r) => (
                <option key={r.id} value={r.id}>
                  {r.name} ({r.permissions.length} Rechte)
                </option>
              ))}
          </NativeSelect>
        </Field>
        <InlineError error={create.error} />
      </form>
    </Dialog>
  );
}

function RenameRoleDialog({ role, onClose }: { role: Role | null; onClose: () => void }) {
  const id = useId();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [name, setName] = useState('');
  const roleId = role?.id;
  const roleName = role?.name ?? '';

  useEffect(() => {
    // Only when another role is opened, not on background refetches.
    if (roleId) setName(roleName);
  }, [roleId]);

  const rename = useMutation({
    mutationFn: () => api.updateRole(role!.id, { name: name.trim() }),
    onSuccess: async (r) => {
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: keys.roles }),
        queryClient.invalidateQueries({ queryKey: keys.users }),
        queryClient.invalidateQueries({ queryKey: keys.groups }),
      ]);
      toast.success(`Rolle heißt jetzt ${r.name}.`);
      onClose();
    },
  });

  function close() {
    onClose();
    rename.reset();
  }

  return (
    <Dialog
      open={role !== null}
      onOpenChange={(next) => !next && close()}
      title="Rolle umbenennen"
      footer={
        <>
          <Button onClick={close}>Abbrechen</Button>
          <Button
            type="submit"
            form={`${id}-form`}
            variant="primary"
            disabled={!name.trim() || name.trim() === role?.name || rename.isPending}
          >
            {rename.isPending && <Spinner />}
            Speichern
          </Button>
        </>
      }
    >
      <form
        id={`${id}-form`}
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (role && name.trim() && name.trim() !== role.name) rename.mutate();
        }}
      >
        <Field label="Name" hint={role?.key} htmlFor={`${id}-name`}>
          <Input id={`${id}-name`} value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" />
        </Field>
        <InlineError error={rename.error} />
      </form>
    </Dialog>
  );
}

