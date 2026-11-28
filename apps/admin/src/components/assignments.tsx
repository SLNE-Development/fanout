import { Button } from '@fanout/ui/components/button';
import { Chip } from '@fanout/ui/components/chip';
import { useConfirm } from '@fanout/ui/components/confirm';
import { NativeSelect } from '@fanout/ui/components/input';
import { PLATFORM_LABEL } from '@fanout/ui/components/misc';
import { InlineError, Spinner } from '@fanout/ui/components/state';
import { useToast } from '@fanout/ui/components/toast';
import { cn } from '@fanout/ui/cn';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { Plus, X } from 'lucide-react';
import { type FormEvent, useId, useState } from 'react';
import { api, type Assignment, type Channel, keys, type Role } from '../api';
import { RoleBadge, ScopeLabel } from './common';

type Target = { user_id: string } | { group_id: string };

function useInvalidateAccess() {
  const queryClient = useQueryClient();
  return () =>
    Promise.all([
      queryClient.invalidateQueries({ queryKey: keys.users }),
      queryClient.invalidateQueries({ queryKey: keys.groups }),
      queryClient.invalidateQueries({ queryKey: keys.roles }),
    ]);
}

/** One role assignment: role badge, scope and a remove button (asks first). */
export function AssignmentRow({
  assignment,
  roles,
  canEdit,
  holder,
  className,
}: {
  assignment: Assignment;
  roles: Role[];
  canEdit: boolean;
  /** Who holds the assignment, for the confirmation ("Lena Hoffmann", "Gruppe Redaktion"). */
  holder: string;
  className?: string;
}) {
  const toast = useToast();
  const confirm = useConfirm();
  const invalidate = useInvalidateAccess();
  const remove = useMutation({
    mutationFn: () => api.deleteAssignment(assignment.id),
    onSuccess: async () => {
      await invalidate();
      toast.success(`Rolle ${assignment.role.name} entfernt.`);
    },
  });
  const role = roles.find((r) => r.id === assignment.role.id);
  const scopeText = assignment.channel ? assignment.channel.display_name : 'alle Kanäle';

  return (
    <div className={cn('flex min-w-0 flex-wrap items-center gap-3 border-t border-line px-3.5 py-2.5', className)}>
      <RoleBadge role={assignment.role} />
      {role && <span className="text-xs text-muted">{role.permissions.length} Rechte</span>}
      <div className="ml-auto flex items-center gap-2.5">
        <span className="text-xs">Gilt für</span>
        <Chip>
          <ScopeLabel channel={assignment.channel} />
        </Chip>
        {canEdit && (
          <Button
            variant="ghost"
            size="icon"
            aria-label={`Zuweisung ${assignment.role.name} für ${scopeText} entfernen`}
            title="Zuweisung entfernen"
            disabled={remove.isPending}
            onClick={() =>
              void confirm({
                title: 'Rolle entfernen?',
                description: (
                  <>
                    <b>{holder}</b> verliert die Rolle <b>{assignment.role.name}</b> für {scopeText} und damit die zugehörigen Rechte.
                  </>
                ),
                confirmLabel: 'Rolle entfernen',
                danger: true,
                onConfirm: () => remove.mutateAsync(),
              })
            }
          >
            {remove.isPending ? <Spinner /> : <X />}
          </Button>
        )}
      </div>
    </div>
  );
}

/** Role + optional channel scope → POST /api/admin/assignments. */
export function AddAssignmentForm({
  target,
  existing,
  roles,
  channels,
  onDone,
  className,
}: {
  target: Target;
  existing: Assignment[];
  roles: Role[];
  channels: Channel[];
  onDone?: () => void;
  className?: string;
}) {
  const id = useId();
  const toast = useToast();
  const invalidate = useInvalidateAccess();
  const [roleId, setRoleId] = useState('');
  const [channelId, setChannelId] = useState('');

  const duplicate = existing.some((a) => a.role.id === roleId && (a.channel?.id ?? '') === channelId);

  const create = useMutation({
    mutationFn: () => api.createAssignment({ ...target, role_id: roleId, ...(channelId ? { channel_id: channelId } : {}) }),
    onSuccess: async (assignment) => {
      await invalidate();
      toast.success(`Rolle ${assignment.role.name} zugewiesen.`);
      setRoleId('');
      setChannelId('');
      onDone?.();
    },
  });

  function submit(event: FormEvent) {
    event.preventDefault();
    if (!roleId || duplicate) return;
    create.mutate();
  }

  return (
    <form onSubmit={submit} className={cn('flex flex-col gap-2', className)}>
      <div className="flex flex-wrap items-end gap-2">
        <div className="flex min-w-[140px] flex-1 flex-col gap-1">
          <label htmlFor={`${id}-role`} className="text-xs font-semibold">
            Rolle
          </label>
          <NativeSelect
            id={`${id}-role`}
            value={roleId}
            onChange={(e) => {
              setRoleId(e.target.value);
              create.reset();
            }}
          >
            <option value="">Rolle wählen…</option>
            {roles.map((r) => (
              <option key={r.id} value={r.id}>
                {r.name}
              </option>
            ))}
          </NativeSelect>
        </div>
        <div className="flex min-w-[160px] flex-1 flex-col gap-1">
          <label htmlFor={`${id}-channel`} className="text-xs font-semibold">
            Gilt für
          </label>
          <NativeSelect
            id={`${id}-channel`}
            value={channelId}
            onChange={(e) => {
              setChannelId(e.target.value);
              create.reset();
            }}
          >
            <option value="">Alle Kanäle</option>
            {channels.map((c) => (
              <option key={c.id} value={c.id}>
                {PLATFORM_LABEL[c.platform]} · {c.display_name}
              </option>
            ))}
          </NativeSelect>
        </div>
        <Button type="submit" disabled={!roleId || duplicate || create.isPending}>
          {create.isPending ? <Spinner /> : <Plus aria-hidden="true" />}
          Zuweisen
        </Button>
      </div>
      {duplicate && <p className="text-xs text-warning">Diese Zuweisung besteht bereits.</p>}
      <InlineError error={create.error} />
    </form>
  );
}
