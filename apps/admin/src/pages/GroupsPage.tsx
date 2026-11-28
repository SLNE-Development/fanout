import { Button } from '@fanout/ui/components/button';
import { Checkbox } from '@fanout/ui/components/checkbox';
import { ConfirmDialog, useConfirm } from '@fanout/ui/components/confirm';
import { Dialog } from '@fanout/ui/components/dialog';
import { Field, Input, Textarea } from '@fanout/ui/components/input';
import { PlatformDot } from '@fanout/ui/components/misc';
import { EmptyState, ErrorState, InlineError, Skeleton, Spinner } from '@fanout/ui/components/state';
import { Table, Td, Th } from '@fanout/ui/components/table';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { plural } from '@fanout/ui/format';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { LayoutGrid, Pencil, Plus, Trash2, UserPlus, Users } from 'lucide-react';
import { type FormEvent, useEffect, useId, useMemo, useState } from 'react';
import { api, type Group, keys } from '../api';
import { AddAssignmentForm, AssignmentRow } from '../components/assignments';
import { Page } from '../components/AppShell';
import { Avatar, PageHeader, QueryError, RoleBadge, SearchInput } from '../components/common';
import { effectivePermissions, summarizePermissions } from '../permissions';
import { setSearchParam, useLocation } from '../router';

function useGroupCache() {
  const queryClient = useQueryClient();
  return {
    replace(group: Group) {
      queryClient.setQueryData<Group[]>(keys.groups, (list) => list?.map((g) => (g.id === group.id ? group : g)));
      void queryClient.invalidateQueries({ queryKey: keys.groups });
      void queryClient.invalidateQueries({ queryKey: keys.users });
    },
    add(group: Group) {
      queryClient.setQueryData<Group[]>(keys.groups, (list) => (list && !list.some((g) => g.id === group.id) ? [...list, group] : list));
      void queryClient.invalidateQueries({ queryKey: keys.groups });
    },
    /** Drops the group from the cache first, so the deleted group never flashes up again. */
    remove(id: string) {
      queryClient.setQueryData<Group[]>(keys.groups, (list) => list?.filter((g) => g.id !== id));
      void queryClient.invalidateQueries({ queryKey: keys.groups });
      void queryClient.invalidateQueries({ queryKey: keys.users });
      void queryClient.invalidateQueries({ queryKey: keys.roles });
    },
  };
}

function groupSummary(group: Group): string {
  const roles = group.assignments
    .map((a) => (a.channel ? `${a.role.name} (nur ${a.channel.display_name})` : a.role.name))
    .filter((v, i, all) => all.indexOf(v) === i);
  return [plural(group.members.length, 'Mitglied', 'Mitglieder'), roles.length ? roles.join(', ') : 'keine Rollen'].join(' · ');
}

export function GroupsPage() {
  const groups = useQuery({ queryKey: keys.groups, queryFn: api.groups });
  const { search } = useLocation();
  const [query, setQuery] = useState('');
  const [creating, setCreating] = useState(false);

  const list = useMemo(() => [...(groups.data ?? [])].sort((a, b) => a.name.localeCompare(b.name, 'de')), [groups.data]);
  const filtered = list.filter((g) => g.name.toLowerCase().includes(query.trim().toLowerCase()));

  const requested = search.get('group');
  const selected = list.find((g) => g.id === requested) ?? list[0];

  // Keep the URL in sync once the list is known (reloads land on the same group).
  useEffect(() => {
    if (groups.isSuccess && selected && requested !== selected.id) setSearchParam('group', selected.id);
    if (groups.isSuccess && !selected && requested) setSearchParam('group', null);
  }, [groups.isSuccess, selected, requested]);

  return (
    <Page>
      <PageHeader
        title="Gruppen"
        count={groups.data?.length}
        description="Gruppen bündeln Benutzer. Rollen, die du einer Gruppe zuweist, gelten für alle Mitglieder."
        actions={
          <Button variant="primary" onClick={() => setCreating(true)}>
            <Plus aria-hidden="true" />
            Gruppe anlegen
          </Button>
        }
      />

      {groups.isError ? (
        <div className="rounded-md border border-line bg-surface">
          <ErrorState error={groups.error} onRetry={() => void groups.refetch()} />
        </div>
      ) : groups.isSuccess && list.length === 0 ? (
        <div className="rounded-md border border-line bg-surface">
          <EmptyState
            icon={<LayoutGrid />}
            title="Noch keine Gruppen"
            description="Lege eine Gruppe an, weise ihr Rollen zu und füge Mitglieder hinzu."
            action={
              <Button variant="primary" onClick={() => setCreating(true)}>
                <Plus aria-hidden="true" />
                Gruppe anlegen
              </Button>
            }
          />
        </div>
      ) : (
        <div className="grid items-start gap-4 lg:grid-cols-[280px_minmax(0,1fr)]">
          <section aria-label="Gruppenliste" className="flex flex-col rounded-md border border-line bg-surface lg:sticky lg:top-0">
            <div className="p-2.5">
              <SearchInput value={query} onChange={setQuery} placeholder="Gruppen suchen…" label="Gruppen suchen" className="max-w-none" />
            </div>
            <div className="max-h-[calc(100vh-220px)] overflow-auto px-2 pb-2">
              {groups.isPending ? (
                <div className="flex flex-col gap-2 px-2.5 py-2" aria-busy="true">
                  {[0, 1, 2].map((i) => (
                    <div key={i} className="flex flex-col gap-1.5 py-1">
                      <Skeleton className="h-3.5 w-32" />
                      <Skeleton className="h-3 w-44" />
                    </div>
                  ))}
                </div>
              ) : filtered.length === 0 ? (
                <p className="px-2 py-4 text-xs text-muted">Keine Gruppe gefunden.</p>
              ) : (
                <ul className="flex flex-col gap-0.5">
                  {filtered.map((g) => {
                    const active = g.id === selected?.id;
                    return (
                      <li key={g.id}>
                        <button
                          type="button"
                          aria-current={active ? 'true' : undefined}
                          onClick={() => setSearchParam('group', g.id)}
                          className={cn(
                            'flex w-full cursor-pointer flex-col items-start gap-0.5 rounded-sm px-2.5 py-2 text-left hover:bg-surface-raised',
                            active && 'bg-surface-raised shadow-[inset_2px_0_0_var(--accent)]',
                          )}
                        >
                          <span className="font-semibold">{g.name}</span>
                          <span className="text-xs text-muted">{groupSummary(g)}</span>
                        </button>
                      </li>
                    );
                  })}
                </ul>
              )}
            </div>
          </section>

          <div className="min-w-0">{groups.isPending ? <GroupDetailSkeleton /> : selected ? <GroupDetail key={selected.id} group={selected} /> : null}</div>
        </div>
      )}

      <GroupFormDialog open={creating} onClose={() => setCreating(false)} />
    </Page>
  );
}

function GroupDetailSkeleton() {
  return (
    <div className="flex flex-col gap-4" aria-busy="true" aria-label="Gruppe wird geladen">
      <div className="flex flex-col gap-2">
        <Skeleton className="h-5 w-48" />
        <Skeleton className="h-3.5 w-72" />
      </div>
      {[0, 1].map((i) => (
        <div key={i} className="flex flex-col gap-3 rounded-md border border-line bg-surface p-3.5">
          <Skeleton className="h-4 w-28" />
          <Skeleton className="h-3.5 w-full" />
          <Skeleton className="h-3.5 w-2/3" />
        </div>
      ))}
    </div>
  );
}

/** Create (no `group`) or rename/describe an existing group. */
function GroupFormDialog({ open, onClose, group }: { open: boolean; onClose: () => void; group?: Group }) {
  const id = useId();
  const toast = useToast();
  const cache = useGroupCache();
  const [name, setName] = useState(group?.name ?? '');
  const [description, setDescription] = useState(group?.description ?? '');

  // Reset the fields whenever the dialog opens (not on background refetches while typing).
  const groupName = group?.name ?? '';
  const groupDescription = group?.description ?? '';
  useEffect(() => {
    if (open) {
      setName(groupName);
      setDescription(groupDescription);
    }
  }, [open]);

  const save = useMutation({
    mutationFn: () =>
      group
        ? api.updateGroup(group.id, { name: name.trim(), description: description.trim() })
        : api.createGroup({ name: name.trim(), description: description.trim() }),
    onSuccess: (g) => {
      if (group) cache.replace(g);
      else {
        cache.add(g);
        setSearchParam('group', g.id);
      }
      toast.success(group ? 'Gruppe gespeichert.' : `Gruppe ${g.name} angelegt.`);
      onClose();
    },
  });

  function close() {
    onClose();
    save.reset();
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    if (name.trim()) save.mutate();
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !next && close()}
      title={group ? 'Gruppe bearbeiten' : 'Gruppe anlegen'}
      footer={
        <>
          <Button onClick={close}>Abbrechen</Button>
          <Button type="submit" form={`${id}-form`} variant="primary" disabled={!name.trim() || save.isPending}>
            {save.isPending && <Spinner />}
            {group ? 'Speichern' : 'Anlegen'}
          </Button>
        </>
      }
    >
      <form id={`${id}-form`} onSubmit={submit} className="flex flex-col gap-4">
        <Field label="Name" htmlFor={`${id}-name`}>
          <Input id={`${id}-name`} value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" required />
        </Field>
        <Field label="Beschreibung" htmlFor={`${id}-desc`} help="Optional – wofür ist die Gruppe da?">
          <Textarea id={`${id}-desc`} value={description} onChange={(e) => setDescription(e.target.value)} className="min-h-20" />
        </Field>
        <InlineError error={save.error} />
      </form>
    </Dialog>
  );
}

function GroupDetail({ group }: { group: Group }) {
  const users = useQuery({ queryKey: keys.users, queryFn: api.users });
  const roles = useQuery({ queryKey: keys.roles, queryFn: api.roles });
  const channels = useQuery({ queryKey: keys.channels, queryFn: api.channels });
  const toast = useToast();
  const confirm = useConfirm();
  const cache = useGroupCache();
  const [editing, setEditing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [assigning, setAssigning] = useState(false);
  const [addingMembers, setAddingMembers] = useState(false);

  const remove = useMutation({
    mutationFn: () => api.deleteGroup(group.id),
    onSuccess: () => {
      setDeleting(false);
      cache.remove(group.id);
      setSearchParam('group', null);
      toast.success(`Gruppe ${group.name} gelöscht.`);
    },
  });

  // Errors are shown where the change was started (confirmation or add dialog), not as an extra toast.
  const setMembers = useMutation({
    mutationFn: (userIds: string[]) => api.setGroupMembers(group.id, userIds),
    onSuccess: (g) => cache.replace(g),
  });

  const usersById = new Map((users.data ?? []).map((u) => [u.id, u]));
  const memberIds = group.members.map((m) => m.id);
  const roleList = roles.data ?? [];
  const channelList = channels.data ?? [];

  function removeMember(member: { id: string; name: string }) {
    void confirm({
      title: 'Mitglied entfernen?',
      description: (
        <>
          <b>{member.name}</b> wird aus <b>{group.name}</b> entfernt und verliert die Rollen, die über diese Gruppe kommen.
        </>
      ),
      confirmLabel: 'Entfernen',
      danger: true,
      onConfirm: () => setMembers.mutateAsync(memberIds.filter((x) => x !== member.id)),
    }).then((done) => {
      if (done) toast.success(`${member.name} aus ${group.name} entfernt.`);
    });
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-0 flex-col gap-1">
          <h2 className="text-lg font-semibold">{group.name}</h2>
          <p className="text-muted">{group.description || 'Keine Beschreibung.'}</p>
        </div>
        <div className="flex items-center gap-2">
          <Button onClick={() => setEditing(true)}>
            <Pencil aria-hidden="true" />
            Bearbeiten
          </Button>
          <Button variant="danger" onClick={() => setDeleting(true)}>
            <Trash2 aria-hidden="true" />
            Löschen
          </Button>
        </div>
      </div>

      <section className="rounded-md border border-line bg-surface" aria-labelledby="group-roles">
        <div className="flex items-center gap-2.5 px-3.5 py-3">
          <h3 id="group-roles" className="text-title font-semibold">
            Rollen
          </h3>
          <span className="text-xs text-muted">{plural(group.assignments.length, 'Zuweisung', 'Zuweisungen')}</span>
          <div className="ml-auto">
            <Button variant="link" aria-expanded={assigning} onClick={() => setAssigning((v) => !v)}>
              {assigning ? 'Schließen' : 'Rolle zuweisen'}
            </Button>
          </div>
        </div>
        {assigning && (
          <div className="border-t border-line bg-surface-sunken/50 px-3.5 py-3">
            {roles.isError ? (
              <QueryError what="Rollen" error={roles.error} onRetry={() => void roles.refetch()} />
            ) : channels.isError ? (
              <QueryError what="Kanäle" error={channels.error} onRetry={() => void channels.refetch()} />
            ) : (
              <AddAssignmentForm
                target={{ group_id: group.id }}
                existing={group.assignments}
                roles={roleList}
                channels={channelList}
                onDone={() => setAssigning(false)}
              />
            )}
          </div>
        )}
        {group.assignments.length === 0 ? (
          <p className="border-t border-line px-3.5 py-3 text-xs text-muted">
            Diese Gruppe hat noch keine Rollen – ihre Mitglieder bekommen über sie keine Rechte.
          </p>
        ) : (
          group.assignments.map((a) => <AssignmentRow key={a.id} assignment={a} roles={roleList} holder={`Die Gruppe ${group.name}`} canEdit />)
        )}
      </section>

      <section className="overflow-hidden rounded-md border border-line bg-surface" aria-labelledby="group-members">
        <div className="flex items-center gap-2.5 px-3.5 py-3">
          <h3 id="group-members" className="text-title font-semibold">
            Mitglieder
          </h3>
          <span className="text-xs text-muted">{group.members.length}</span>
          {setMembers.isPending && <Spinner className="text-muted" />}
          <div className="ml-auto">
            <Button variant="link" onClick={() => setAddingMembers(true)}>
              Mitglied hinzufügen
            </Button>
          </div>
        </div>
        {users.isError && (
          <QueryError
            what="Benutzerdetails"
            error={users.error}
            onRetry={() => void users.refetch()}
            className="mx-3.5 mb-3"
          />
        )}
        {group.members.length === 0 ? (
          <div className="border-t border-line">
            <EmptyState icon={<Users />} title="Keine Mitglieder" description="Füge Benutzer hinzu, damit die Rollen dieser Gruppe für sie gelten." />
          </div>
        ) : (
          <div className="overflow-x-auto border-t border-line">
            <Table>
              <thead>
                <tr>
                  <Th>Name</Th>
                  <Th>Weitere Gruppen</Th>
                  <Th>Direkte Rollen</Th>
                  <Th>
                    <span className="sr-only">Entfernen</span>
                  </Th>
                </tr>
              </thead>
              <tbody className="[&>tr:first-child>td]:border-t-0">
                {[...group.members]
                  .sort((a, b) => a.name.localeCompare(b.name, 'de'))
                  .map((m) => {
                    const u = usersById.get(m.id);
                    const otherGroups = u?.groups.filter((g) => g.id !== group.id) ?? [];
                    return (
                      <tr key={m.id}>
                        <Td>
                          <div className="flex items-center gap-2.5">
                            <Avatar name={m.name} />
                            <div className="min-w-0">
                              <div>{m.name}</div>
                              <div className="text-xs text-muted">{m.email}</div>
                            </div>
                          </div>
                        </Td>
                        <Td>{otherGroups.length ? otherGroups.map((g) => g.name).join(', ') : <span className="text-muted">—</span>}</Td>
                        <Td>
                          {u && u.assignments.length ? (
                            <div className="flex flex-wrap gap-1">
                              {u.assignments.map((a) => (
                                <RoleBadge key={a.id} role={{ key: a.role.key, name: a.channel ? `${a.role.name} · ${a.channel.display_name}` : a.role.name }} />
                              ))}
                            </div>
                          ) : (
                            <span className="text-muted">—</span>
                          )}
                        </Td>
                        <Td className="text-right">
                          <Button
                            variant="ghost"
                            size="sm"
                            disabled={setMembers.isPending}
                            aria-label={`${m.name} aus ${group.name} entfernen`}
                            onClick={() => removeMember(m)}
                          >
                            Entfernen
                          </Button>
                        </Td>
                      </tr>
                    );
                  })}
              </tbody>
            </Table>
          </div>
        )}
      </section>

      <section className="rounded-md border border-line bg-surface" aria-labelledby="group-access">
        <div className="flex items-center gap-2.5 px-3.5 py-3">
          <h3 id="group-access" className="text-title font-semibold">
            Wirksamer Zugriff
          </h3>
          <span className="text-xs text-muted">berechnet aus allen Rollen dieser Gruppe</span>
        </div>
        <div className="border-t border-line p-3.5">
          {channels.isError ? (
            <QueryError what="Kanäle" error={channels.error} onRetry={() => void channels.refetch()} />
          ) : roles.isError ? (
            <QueryError what="Rollen" error={roles.error} onRetry={() => void roles.refetch()} />
          ) : channels.isPending || roles.isPending ? (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(220px,1fr))] gap-3" aria-busy="true">
              {[0, 1].map((i) => (
                <Skeleton key={i} className="h-[62px] rounded-[5px]" />
              ))}
            </div>
          ) : channelList.length === 0 ? (
            <p className="text-xs text-muted">Noch keine Kanäle verbunden.</p>
          ) : (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(220px,1fr))] gap-3">
              {channelList.map((c) => {
                const perms = summarizePermissions(effectivePermissions(group.assignments, roleList, c));
                return (
                  <div key={c.id} className="flex flex-col gap-2 rounded-[5px] border border-line p-3">
                    <PlatformDot platform={c.platform} label={c.display_name} className="font-semibold" />
                    <span className={cn('text-xs text-muted', !perms.length && 'italic')}>{perms.length ? perms.join(' · ') : 'Kein Zugriff'}</span>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </section>

      <GroupFormDialog open={editing} onClose={() => setEditing(false)} group={group} />
      <AddMembersDialog
        open={addingMembers}
        onClose={() => setAddingMembers(false)}
        group={group}
        users={users.data ?? []}
        usersError={users.isError ? users.error : null}
        onSave={(ids) => setMembers.mutateAsync([...memberIds, ...ids])}
      />
      <ConfirmDialog
        open={deleting}
        onOpenChange={(next) => {
          setDeleting(next);
          if (!next) remove.reset();
        }}
        title="Gruppe löschen?"
        confirmLabel="Gruppe löschen"
        danger
        pending={remove.isPending}
        error={remove.error}
        onConfirm={() => remove.mutate()}
        description={
          <>
            <b>{group.name}</b> wird gelöscht. {plural(group.members.length, 'Mitglied verliert', 'Mitglieder verlieren')} die Rollen, die sie über
            diese Gruppe hatten. Die Benutzer selbst bleiben erhalten.
          </>
        }
      />
    </div>
  );
}

function AddMembersDialog({
  open,
  onClose,
  group,
  users,
  usersError,
  onSave,
}: {
  open: boolean;
  onClose: () => void;
  group: Group;
  users: { id: string; name: string; email: string; is_active: boolean }[];
  usersError: unknown;
  onSave: (userIds: string[]) => Promise<unknown>;
}) {
  const toast = useToast();
  const [query, setQuery] = useState('');
  const [picked, setPicked] = useState<string[]>([]);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);

  useEffect(() => {
    if (open) {
      setQuery('');
      setPicked([]);
      setError(null);
    }
  }, [open]);

  const memberIds = new Set(group.members.map((m) => m.id));
  const q = query.trim().toLowerCase();
  const candidates = users
    .filter((u) => !memberIds.has(u.id))
    .filter((u) => !q || u.name.toLowerCase().includes(q) || u.email.toLowerCase().includes(q))
    .sort((a, b) => a.name.localeCompare(b.name, 'de'));

  async function save() {
    setPending(true);
    setError(null);
    try {
      await onSave(picked);
      toast.success(picked.length === 1 ? 'Mitglied hinzugefügt.' : `${picked.length} Mitglieder hinzugefügt.`);
      onClose();
    } catch (e) {
      setError(e);
    } finally {
      setPending(false);
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !next && !pending && onClose()}
      title={`Mitglieder zu ${group.name} hinzufügen`}
      footer={
        <>
          <Button onClick={onClose} disabled={pending}>
            Abbrechen
          </Button>
          <Button variant="primary" disabled={picked.length === 0 || pending} onClick={() => void save()}>
            {pending ? <Spinner /> : <UserPlus aria-hidden="true" />}
            {picked.length > 1 ? `${picked.length} hinzufügen` : 'Hinzufügen'}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <SearchInput value={query} onChange={setQuery} placeholder="Name oder E-Mail suchen…" label="Benutzer suchen" className="max-w-none" />
        {usersError ? (
          <InlineError error={usersError} />
        ) : candidates.length === 0 ? (
          <p className="py-4 text-center text-xs text-muted">
            {users.length === memberIds.size ? 'Alle Benutzer sind bereits Mitglied.' : 'Kein Benutzer gefunden.'}
          </p>
        ) : (
          <ul className="flex max-h-[320px] flex-col overflow-auto rounded-md border border-line">
            {candidates.map((u) => {
              const on = picked.includes(u.id);
              return (
                <li key={u.id} className="border-t border-line first:border-t-0">
                  <label className="flex cursor-pointer items-center gap-2.5 px-3 py-2 hover:bg-surface-raised">
                    <Checkbox
                      checked={on}
                      aria-label={u.name}
                      onCheckedChange={(checked) => setPicked((ids) => (checked ? [...ids, u.id] : ids.filter((x) => x !== u.id)))}
                    />
                    <Avatar name={u.name} />
                    <div className="min-w-0">
                      <div className={cn(!u.is_active && 'text-muted')}>
                        {u.name}
                        {!u.is_active && <span className="text-xs"> (deaktiviert)</span>}
                      </div>
                      <div className="text-xs text-muted">{u.email}</div>
                    </div>
                  </label>
                </li>
              );
            })}
          </ul>
        )}
        {/* Only the save error – the users error above already covers loading problems. */}
        {!usersError && <InlineError error={error} />}
      </div>
    </Dialog>
  );
}
