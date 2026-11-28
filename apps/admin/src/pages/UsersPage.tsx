import { Badge } from '@fanout/ui/components/badge';
import { Button } from '@fanout/ui/components/button';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { Chip, ToggleChip } from '@fanout/ui/components/chip';
import { useConfirm } from '@fanout/ui/components/confirm';
import { CopyButton } from '@fanout/ui/components/copy';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Input } from '@fanout/ui/components/input';
import { Notice } from '@fanout/ui/components/notice';
import { EmptyState, ErrorState, InlineError, LoadingState, Spinner } from '@fanout/ui/components/state';
import { Switch } from '@fanout/ui/components/switch';
import { Table, Td, Th } from '@fanout/ui/components/table';
import { RelativeTime } from '@fanout/ui/components/time';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { formatDate } from '@fanout/ui/format';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Check, Pencil, Plus, Users } from 'lucide-react';
import { type FormEvent, type ReactNode, useId, useMemo, useRef, useState } from 'react';
import { api, type Assignment, type Channel, type Group, keys, type Role, type User } from '../api';
import { useCurrentUser } from '../auth';
import { AddAssignmentForm, AssignmentRow } from '../components/assignments';
import { Page } from '../components/AppShell';
import { Avatar, PageHeader, QueryError, RoleBadge, ScopeLabel, SearchInput } from '../components/common';
import { MIN_PASSWORD_LENGTH, PasswordField } from '../components/PasswordField';
import { isValidEmail } from '../format';
import { describeAssignments } from '../permissions';

type StatusFilter = 'all' | 'active' | 'inactive' | 'admins';

const FILTERS: { value: StatusFilter; label: string }[] = [
  { value: 'all', label: 'Alle' },
  { value: 'active', label: 'Aktiv' },
  { value: 'inactive', label: 'Deaktiviert' },
  { value: 'admins', label: 'Admins' },
];

type InheritedAssignment = Assignment & { via: { id: string; name: string } };

/** Role assignments a user gets through their groups. */
function inheritedAssignments(user: User, groupsById: Map<string, Group>): InheritedAssignment[] {
  const out: InheritedAssignment[] = [];
  for (const g of user.groups) {
    const group = groupsById.get(g.id);
    if (!group) continue;
    for (const a of group.assignments) out.push({ ...a, via: { id: g.id, name: group.name } });
  }
  return out;
}

function isAdmin(user: User, groupsById: Map<string, Group>) {
  return [...user.assignments, ...inheritedAssignments(user, groupsById)].some((a) => a.role.key === 'admin');
}

function useReplaceUserInCache() {
  const queryClient = useQueryClient();
  return (user: User) => {
    queryClient.setQueryData<User[]>(keys.users, (list) => list?.map((u) => (u.id === user.id ? user : u)));
    void queryClient.invalidateQueries({ queryKey: keys.users });
    void queryClient.invalidateQueries({ queryKey: keys.groups });
  };
}

type SheetState = { mode: 'create' } | { mode: 'edit'; id: string } | null;

export function UsersPage() {
  const users = useQuery({ queryKey: keys.users, queryFn: api.users });
  const groups = useQuery({ queryKey: keys.groups, queryFn: api.groups });
  const roles = useQuery({ queryKey: keys.roles, queryFn: api.roles });
  const channels = useQuery({ queryKey: keys.channels, queryFn: api.channels });

  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<StatusFilter>('all');
  const [sheet, setSheet] = useState<SheetState>(null);

  const groupsById = useMemo(() => new Map((groups.data ?? []).map((g) => [g.id, g])), [groups.data]);

  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    return (users.data ?? [])
      .filter((u) => !q || u.name.toLowerCase().includes(q) || u.email.toLowerCase().includes(q))
      .filter((u) => {
        if (filter === 'active') return u.is_active;
        if (filter === 'inactive') return !u.is_active;
        if (filter === 'admins') return isAdmin(u, groupsById);
        return true;
      })
      .sort((a, b) => Number(b.is_active) - Number(a.is_active) || a.name.localeCompare(b.name, 'de'));
  }, [users.data, query, filter, groupsById]);

  const editing = sheet?.mode === 'edit' ? users.data?.find((u) => u.id === sheet.id) : undefined;

  return (
    <Page>
      <PageHeader
        title="Benutzer"
        count={users.data?.length}
        actions={
          <Button variant="primary" onClick={() => setSheet({ mode: 'create' })}>
            <Plus aria-hidden="true" />
            Benutzer anlegen
          </Button>
        }
      />

      <div className="flex flex-wrap items-center gap-2.5">
        <SearchInput value={query} onChange={setQuery} placeholder="Name oder E-Mail suchen…" label="Benutzer suchen" />
        <div className="flex flex-wrap gap-1.5" role="group" aria-label="Nach Status filtern">
          {FILTERS.map((f) => (
            <ToggleChip key={f.value} pressed={filter === f.value} onClick={() => setFilter(f.value)}>
              {f.label}
            </ToggleChip>
          ))}
        </div>
      </div>

      {groups.isError && (
        <QueryError what="Gruppen" error={groups.error} onRetry={() => void groups.refetch()} className="max-w-3xl" />
      )}

      <div className="overflow-hidden rounded-md border border-line bg-surface">
        {users.isPending ? (
          <LoadingState label="Benutzer werden geladen…" />
        ) : users.isError ? (
          <ErrorState error={users.error} onRetry={() => void users.refetch()} />
        ) : visible.length === 0 ? (
          <EmptyState
            icon={<Users />}
            title={users.data.length === 0 ? 'Noch keine Benutzer' : 'Keine Treffer'}
            description={users.data.length === 0 ? 'Lege den ersten Benutzer an.' : 'Suche oder Filter anpassen.'}
          />
        ) : (
          <div className="overflow-x-auto">
            <Table>
              <thead>
                <tr>
                  <Th>Name</Th>
                  <Th>Gruppen</Th>
                  <Th>Rollen</Th>
                  <Th>Status</Th>
                  <Th>Letzte Anmeldung</Th>
                  <Th>
                    <span className="sr-only">Aktionen</span>
                  </Th>
                </tr>
              </thead>
              <tbody className="[&>tr:first-child>td]:border-t-0">
                {visible.map((u) => (
                  <UserRow key={u.id} user={u} groupsById={groupsById} onEdit={() => setSheet({ mode: 'edit', id: u.id })} />
                ))}
              </tbody>
            </Table>
          </div>
        )}
      </div>
      <p className="text-xs text-muted">Benutzer werden nie gelöscht, sondern deaktiviert – ihre Posts und Audit-Einträge bleiben erhalten.</p>

      <CreateUserSheet
        open={sheet?.mode === 'create'}
        onClose={() => setSheet(null)}
        onEdit={(id) => setSheet({ mode: 'edit', id })}
        groups={groups}
        roles={roles}
      />
      {editing && (
        <EditUserSheet
          key={editing.id}
          user={editing}
          onClose={() => setSheet(null)}
          groups={groups}
          groupsById={groupsById}
          roles={roles}
          channels={channels}
        />
      )}
    </Page>
  );
}

function UserRow({ user, groupsById, onEdit }: { user: User; groupsById: Map<string, Group>; onEdit: () => void }) {
  const inherited = inheritedAssignments(user, groupsById);
  return (
    <tr className="cursor-pointer hover:bg-surface-raised/60" onClick={onEdit}>
      <Td>
        <div className="flex items-center gap-2.5">
          <Avatar name={user.name} />
          <div className="min-w-0">
            <div className={cn('font-semibold', !user.is_active && 'text-muted')}>{user.name}</div>
            <div className="text-xs text-muted">{user.email}</div>
          </div>
        </div>
      </Td>
      <Td>
        {user.groups.length ? (
          <div className="flex flex-wrap gap-1">
            {user.groups.map((g) => (
              <Chip key={g.id}>{g.name}</Chip>
            ))}
          </div>
        ) : (
          <span className="text-muted">—</span>
        )}
      </Td>
      <Td>
        {user.assignments.length === 0 && inherited.length === 0 ? (
          <span className="text-muted">—</span>
        ) : (
          <div className="flex flex-col">
            {user.assignments.length > 0 && <span>{describeAssignments(user.assignments)}</span>}
            {inherited.length > 0 && <span className="text-xs text-muted">über Gruppen: {describeAssignments(inherited)}</span>}
          </div>
        )}
      </Td>
      <Td>{user.is_active ? <Badge tone="success">Aktiv</Badge> : <Badge tone="muted">Deaktiviert</Badge>}</Td>
      <Td className="whitespace-nowrap text-muted">
        <RelativeTime value={user.last_login_at} fallback="noch nie" />
      </Td>
      <Td className="text-right">
        <Button
          variant="ghost"
          size="icon"
          aria-label={`${user.name} bearbeiten`}
          onClick={(e) => {
            e.stopPropagation();
            onEdit();
          }}
        >
          <Pencil />
        </Button>
      </Td>
    </tr>
  );
}

function SheetSection({ title, meta, children, className }: { title: string; meta?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={cn('flex flex-col gap-2.5 border-t border-line pt-4 first:border-t-0 first:pt-0', className)}>
      <div className="flex items-baseline gap-2">
        <h3 className="text-ui font-semibold">{title}</h3>
        {meta && <span className="text-xs text-muted">{meta}</span>}
      </div>
      {children}
    </section>
  );
}

// ---------------------------------------------------------------------------------------------------------------
// Create

type ListQuery<T> = { data: T[] | undefined; error: unknown; isError: boolean; refetch: () => unknown };

function CreateUserSheet({
  open,
  onClose,
  onEdit,
  groups: groupsQuery,
  roles: rolesQuery,
}: {
  open: boolean;
  onClose: () => void;
  onEdit: (id: string) => void;
  groups: ListQuery<Group>;
  roles: ListQuery<Role>;
}) {
  const id = useId();
  const queryClient = useQueryClient();
  const toast = useToast();
  const passwordRef = useRef<HTMLElement>(null);
  const [name, setName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [groupIds, setGroupIds] = useState<string[]>([]);
  const [roleIds, setRoleIds] = useState<string[]>([]);
  const [submitted, setSubmitted] = useState(false);
  const [created, setCreated] = useState<{ user: User; password: string } | null>(null);
  const groups = groupsQuery.data ?? [];
  const roles = rolesQuery.data ?? [];

  function reset() {
    setName('');
    setEmail('');
    setPassword('');
    setGroupIds([]);
    setRoleIds([]);
    setSubmitted(false);
    setCreated(null);
    create.reset();
  }

  const create = useMutation({
    mutationFn: () =>
      api.createUser({ name: name.trim(), email: email.trim(), password, group_ids: groupIds, role_ids: roleIds }),
    onSuccess: (user) => {
      setCreated({ user, password });
      toast.success(`${user.name} wurde angelegt.`);
      // Put the new user into the list right away, so "Rollen & Kanäle bearbeiten" can open it before the refetch.
      queryClient.setQueryData<User[]>(keys.users, (list) => (list && !list.some((u) => u.id === user.id) ? [...list, user] : list));
      void queryClient.invalidateQueries({ queryKey: keys.users });
      void queryClient.invalidateQueries({ queryKey: keys.groups });
      void queryClient.invalidateQueries({ queryKey: keys.roles });
    },
  });

  const nameError = submitted && !name.trim() ? 'Bitte einen Namen eingeben.' : undefined;
  const emailError = submitted && !isValidEmail(email) ? 'Bitte eine gültige E-Mail-Adresse eingeben.' : undefined;
  const passwordError =
    submitted && password.length < MIN_PASSWORD_LENGTH ? `Mindestens ${MIN_PASSWORD_LENGTH} Zeichen (aktuell ${password.length}).` : undefined;

  function submit(event: FormEvent) {
    event.preventDefault();
    setSubmitted(true);
    if (!name.trim() || !isValidEmail(email) || password.length < MIN_PASSWORD_LENGTH) return;
    create.mutate();
  }

  function close() {
    onClose();
    reset();
  }

  const groupRoles = groups
    .filter((g) => groupIds.includes(g.id))
    .flatMap((g) => g.assignments.map((a) => a.role.name))
    .filter((v, i, all) => all.indexOf(v) === i);

  const formId = `${id}-form`;

  return (
    <Dialog
      side
      open={open}
      onOpenChange={(next) => !next && close()}
      title={created ? 'Benutzer angelegt' : 'Benutzer anlegen'}
      footer={
        created ? (
          <>
            <Button
              onClick={() => {
                const userId = created.user.id;
                reset();
                onEdit(userId);
              }}
            >
              Rollen & Kanäle bearbeiten
            </Button>
            <Button variant="primary" onClick={close}>
              Fertig
            </Button>
          </>
        ) : (
          <>
            <Button onClick={close}>Abbrechen</Button>
            <Button type="submit" form={formId} variant="primary" disabled={create.isPending}>
              {create.isPending && <Spinner />}
              Anlegen
            </Button>
          </>
        )
      }
    >
      {created ? (
        <div className="flex flex-col gap-4">
          <Notice tone="success">
            <b>{created.user.name}</b> kann sich ab sofort mit <span className="font-mono text-xs">{created.user.email}</span> anmelden.
          </Notice>
          <Field label="Startpasswort" help="Gib das Passwort auf sicherem Weg weiter. Es wird hier nur einmal angezeigt.">
            <div className="flex items-center gap-1.5">
              <code
                ref={passwordRef}
                className="flex h-7.5 min-w-0 flex-1 items-center truncate rounded-sm border border-line bg-surface-sunken px-2.5 font-mono text-sm select-all"
              >
                {created.password}
              </code>
              <CopyButton value={created.password} label="Passwort kopieren" copiedLabel="Passwort kopiert" target={passwordRef} variant="default" size="icon" />
            </div>
          </Field>
        </div>
      ) : (
        <form id={formId} onSubmit={submit} noValidate className="flex flex-col gap-4">
          <Field label="Name" htmlFor={`${id}-name`} error={nameError}>
            <Input id={`${id}-name`} value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" aria-invalid={!!nameError || undefined} />
          </Field>
          <Field label="E-Mail" htmlFor={`${id}-email`} error={emailError}>
            <Input
              id={`${id}-email`}
              type="email"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              autoComplete="off"
              aria-invalid={!!emailError || undefined}
            />
          </Field>
          <Field
            label="Startpasswort"
            htmlFor={`${id}-password`}
            error={passwordError}
            help={`Mindestens ${MIN_PASSWORD_LENGTH} Zeichen. Mit dem Zauberstab erzeugst du ein sicheres Passwort.`}
          >
            <PasswordField id={`${id}-password`} value={password} onChange={setPassword} invalid={!!passwordError} />
          </Field>
          <Field
            label="Gruppen"
            help={
              groupsQuery.isError
                ? undefined
                : groups.length === 0
                  ? 'Es gibt noch keine Gruppen.'
                  : groupRoles.length
                    ? `Rollen kommen über die Gruppe: ${groupRoles.join(', ')}.`
                    : 'Über Gruppen bekommt der Benutzer deren Rollen.'
            }
          >
            {groupsQuery.isError ? (
              <QueryError what="Gruppen" error={groupsQuery.error} onRetry={() => void groupsQuery.refetch()} />
            ) : (
              <div className="flex flex-wrap gap-1.5" role="group" aria-label="Gruppen">
                {groups.map((g) => {
                  const on = groupIds.includes(g.id);
                  return (
                    <ToggleChip
                      key={g.id}
                      pressed={on}
                      onClick={() => setGroupIds((ids) => (on ? ids.filter((x) => x !== g.id) : [...ids, g.id]))}
                    >
                      {on && <Check aria-hidden="true" />}
                      {g.name}
                    </ToggleChip>
                  );
                })}
              </div>
            )}
          </Field>
          <Field label="Zusätzliche Rollen" help="Gelten für alle Kanäle. Auf einzelne Kanäle beschränken kannst du nach dem Anlegen.">
            {rolesQuery.isError ? (
              <QueryError what="Rollen" error={rolesQuery.error} onRetry={() => void rolesQuery.refetch()} />
            ) : (
              <div className="flex flex-col gap-2" role="group" aria-label="Zusätzliche Rollen">
                {roles.map((r) => {
                  const on = roleIds.includes(r.id);
                  return (
                    <label key={r.id} className="flex cursor-pointer items-center gap-2.5">
                      <Checkbox
                        checked={on}
                        aria-label={r.name}
                        onCheckedChange={(checked) => setRoleIds((ids) => (checked ? [...ids, r.id] : ids.filter((x) => x !== r.id)))}
                      />
                      <RoleBadge role={r} />
                      <span className="text-xs text-muted">{r.permissions.length} Rechte</span>
                    </label>
                  );
                })}
              </div>
            )}
          </Field>
          <InlineError error={create.error} />
        </form>
      )}
    </Dialog>
  );
}

// ---------------------------------------------------------------------------------------------------------------
// Edit

function EditUserSheet({
  user,
  onClose,
  groups: groupsQuery,
  groupsById,
  roles: rolesQuery,
  channels: channelsQuery,
}: {
  user: User;
  onClose: () => void;
  groups: ListQuery<Group>;
  groupsById: Map<string, Group>;
  roles: ListQuery<Role>;
  channels: ListQuery<Channel>;
}) {
  const id = useId();
  const me = useCurrentUser();
  const toast = useToast();
  const confirm = useConfirm();
  const replaceUser = useReplaceUserInCache();
  const isSelf = me.id === user.id;
  const groups = groupsQuery.data ?? [];
  const roles = rolesQuery.data ?? [];
  const channels = channelsQuery.data ?? [];

  const [name, setName] = useState(user.name);
  const [email, setEmail] = useState(user.email);
  const [password, setPassword] = useState('');
  const [profileSubmitted, setProfileSubmitted] = useState(false);

  const profileDirty = name.trim() !== user.name || email.trim() !== user.email;
  const nameError = !name.trim() ? 'Bitte einen Namen eingeben.' : undefined;
  const emailError = !isValidEmail(email) ? 'Bitte eine gültige E-Mail-Adresse eingeben.' : undefined;
  const showProfileErrors = profileSubmitted || email.trim() !== user.email;

  const saveProfile = useMutation({
    mutationFn: () =>
      api.updateUser(user.id, {
        ...(name.trim() !== user.name ? { name: name.trim() } : {}),
        ...(email.trim() !== user.email ? { email: email.trim() } : {}),
      }),
    onSuccess: (u) => {
      replaceUser(u);
      setProfileSubmitted(false);
      toast.success('Stammdaten gespeichert.');
    },
  });

  const setActive = useMutation({
    mutationFn: (active: boolean) => api.updateUser(user.id, { is_active: active }),
    onSuccess: (u) => {
      replaceUser(u);
      toast.success(u.is_active ? `${u.name} ist wieder aktiv.` : `${u.name} wurde deaktiviert und abgemeldet.`);
    },
  });

  function changeActive(active: boolean) {
    if (active) {
      setActive.mutate(true);
      return;
    }
    void confirm({
      title: 'Konto deaktivieren?',
      description: (
        <>
          <b>{user.name}</b> wird sofort abgemeldet und kann sich nicht mehr anmelden. Posts und Audit-Einträge bleiben erhalten; du kannst das
          Konto jederzeit wieder aktivieren.
        </>
      ),
      confirmLabel: 'Deaktivieren',
      danger: true,
      onConfirm: () => setActive.mutateAsync(false),
    });
  }

  const resetPassword = useMutation({
    mutationFn: () => api.updateUser(user.id, { password }),
    onSuccess: (u) => {
      replaceUser(u);
      toast.success('Neues Passwort gesetzt.');
      setPassword('');
    },
  });

  const saveGroups = useMutation({
    mutationFn: (ids: string[]) => api.setUserGroups(user.id, ids),
    onSuccess: (u) => replaceUser(u),
    onError: (e) => toast.error('Gruppen nicht gespeichert', e),
  });

  const inherited = inheritedAssignments(user, groupsById);
  const passwordTooShort = password.length > 0 && password.length < MIN_PASSWORD_LENGTH;

  return (
    <Dialog side open onOpenChange={(next) => !next && onClose()} title={user.name} description={user.email}>
      <div className="flex flex-col gap-5">
        <SheetSection title="Stammdaten">
          <form
            className="flex flex-col gap-3"
            noValidate
            onSubmit={(e) => {
              e.preventDefault();
              setProfileSubmitted(true);
              if (profileDirty && !nameError && !emailError) saveProfile.mutate();
            }}
          >
            <Field label="Name" htmlFor={`${id}-name`} error={profileSubmitted ? nameError : undefined}>
              <Input
                id={`${id}-name`}
                value={name}
                onChange={(e) => setName(e.target.value)}
                autoComplete="off"
                aria-invalid={(profileSubmitted && !!nameError) || undefined}
              />
            </Field>
            <Field label="E-Mail" htmlFor={`${id}-email`} error={showProfileErrors ? emailError : undefined}>
              <Input
                id={`${id}-email`}
                type="email"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                autoComplete="off"
                aria-invalid={(showProfileErrors && !!emailError) || undefined}
              />
            </Field>
            <InlineError error={saveProfile.error} />
            <div className="flex justify-end gap-2">
              {profileDirty && (
                <Button
                  onClick={() => {
                    setName(user.name);
                    setEmail(user.email);
                    setProfileSubmitted(false);
                    saveProfile.reset();
                  }}
                >
                  Zurücksetzen
                </Button>
              )}
              <Button type="submit" variant="primary" disabled={!profileDirty || !!nameError || !!emailError || saveProfile.isPending}>
                {saveProfile.isPending && <Spinner />}
                Speichern
              </Button>
            </div>
          </form>
        </SheetSection>

        <SheetSection title="Status">
          <div className="flex items-center gap-2.5">
            <Switch checked={user.is_active} disabled={isSelf || setActive.isPending} aria-label="Konto aktiv" onCheckedChange={changeActive} />
            <span className="text-xs">{user.is_active ? 'Konto aktiv – kann sich anmelden' : 'Deaktiviert – Anmeldung gesperrt'}</span>
            {setActive.isPending && <Spinner className="text-muted" />}
          </div>
          <p className="text-xs text-muted">
            {isSelf ? 'Dein eigenes Konto kannst du nicht deaktivieren.' : 'Deaktivieren beendet alle offenen Sitzungen dieser Person sofort.'}
          </p>
          {/* Errors of deactivating are shown in the confirmation; this one is for re-activating. */}
          {user.is_active ? null : <InlineError error={setActive.error} />}
        </SheetSection>

        <SheetSection title="Passwort zurücksetzen">
          <form
            className="flex flex-col gap-2"
            onSubmit={(e) => {
              e.preventDefault();
              if (password.length >= MIN_PASSWORD_LENGTH) resetPassword.mutate();
            }}
          >
            <PasswordField id={`${id}-password`} value={password} onChange={setPassword} invalid={passwordTooShort} describedBy={`${id}-password-help`} />
            <p id={`${id}-password-help`} className={cn('text-xs', passwordTooShort ? 'text-danger' : 'text-muted')}>
              {passwordTooShort
                ? `Mindestens ${MIN_PASSWORD_LENGTH} Zeichen (aktuell ${password.length}).`
                : 'Neues Passwort eingeben oder erzeugen und sicher weitergeben.'}
            </p>
            <InlineError error={resetPassword.error} />
            <div className="flex justify-end">
              <Button type="submit" disabled={password.length < MIN_PASSWORD_LENGTH || resetPassword.isPending}>
                {resetPassword.isPending && <Spinner />}
                Passwort setzen
              </Button>
            </div>
          </form>
        </SheetSection>

        <SheetSection title="Gruppen" meta={saveGroups.isPending ? 'wird gespeichert…' : undefined}>
          {groupsQuery.isError ? (
            <QueryError what="Gruppen" error={groupsQuery.error} onRetry={() => void groupsQuery.refetch()} />
          ) : groups.length === 0 ? (
            <p className="text-xs text-muted">Es gibt noch keine Gruppen.</p>
          ) : (
            <div className="flex flex-wrap gap-1.5" role="group" aria-label="Gruppen">
              {groups.map((g) => {
                const on = user.groups.some((x) => x.id === g.id);
                return (
                  <ToggleChip
                    key={g.id}
                    pressed={on}
                    disabled={saveGroups.isPending}
                    onClick={() => {
                      const ids = user.groups.map((x) => x.id);
                      saveGroups.mutate(on ? ids.filter((x) => x !== g.id) : [...ids, g.id]);
                    }}
                  >
                    {on && <Check aria-hidden="true" />}
                    {g.name}
                  </ToggleChip>
                );
              })}
            </div>
          )}
        </SheetSection>

        <SheetSection title="Rollen" meta={`${user.assignments.length} direkt`}>
          <div className="overflow-hidden rounded-md border border-line">
            {user.assignments.length === 0 ? (
              <p className="px-3.5 py-2.5 text-xs text-muted">Keine direkten Rollen.</p>
            ) : (
              user.assignments.map((a) => (
                <AssignmentRow key={a.id} assignment={a} roles={roles} holder={user.name} canEdit className="px-3 py-2 first:border-t-0" />
              ))
            )}
          </div>
          {rolesQuery.isError ? (
            <QueryError what="Rollen" error={rolesQuery.error} onRetry={() => void rolesQuery.refetch()} />
          ) : channelsQuery.isError ? (
            <QueryError what="Kanäle" error={channelsQuery.error} onRetry={() => void channelsQuery.refetch()} />
          ) : (
            <AddAssignmentForm target={{ user_id: user.id }} existing={user.assignments} roles={roles} channels={channels} />
          )}
          {inherited.length > 0 && (
            <div className="flex flex-col gap-1.5">
              <span className="text-xs font-semibold text-muted">Über Gruppen</span>
              <ul className="flex flex-col gap-1.5">
                {inherited.map((a) => (
                  <li key={`${a.via.id}-${a.id}`} className="flex flex-wrap items-center gap-2 text-xs">
                    <RoleBadge role={a.role} />
                    <span className="text-muted">über {a.via.name}</span>
                    <span className="ml-auto text-muted">
                      <ScopeLabel channel={a.channel} />
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </SheetSection>

        <p className="border-t border-line pt-4 text-xs text-muted">
          Angelegt am {formatDate(user.created_at)} · Letzte Anmeldung: <RelativeTime value={user.last_login_at} fallback="noch nie" />
        </p>
      </div>
    </Dialog>
  );
}
