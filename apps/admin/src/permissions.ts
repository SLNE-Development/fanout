import type { Assignment, ChannelRef, Role } from './api';

/** Short verbs for the "effective access" summary; several keys collapse into one word. */
const SHORT: [key: string, label: string][] = [
  ['post.view', 'Ansehen'],
  ['post.create', 'Posten'],
  ['post.edit.own', 'Bearbeiten'],
  ['post.edit.any', 'Bearbeiten'],
  ['post.submit', 'Einreichen'],
  ['post.approve', 'Freigeben'],
  ['post.publish', 'Planen'],
  ['post.visibility', 'Sichtbarkeit'],
  ['post.delete', 'Löschen'],
  ['asset.view', 'Assets'],
  ['asset.upload', 'Assets'],
  ['asset.manage', 'Assets'],
  ['analytics.view', 'Analytics'],
  ['analytics.export', 'Export'],
  ['abtest.manage', 'Titel-Tests'],
  ['comment.view', 'Kommentare'],
  ['comment.moderate', 'Kommentare beantworten'],
  ['trend.view', 'Trends'],
  ['trend.manage', 'Trends'],
  ['planning.manage', 'Planung'],
  ['channel.view', 'Kanal sehen'],
  ['channel.manage', 'Kanal verwalten'],
  ['admin.access', 'Admin'],
  ['user.manage', 'Admin'],
  ['role.manage', 'Admin'],
  ['audit.view', 'Admin'],
  ['integration.manage', 'Admin'],
];

/** "Posten · Planen · Freigeben · Analytics" for a set of permission keys, in a fixed order. */
export function summarizePermissions(permissions: Iterable<string>): string[] {
  const set = new Set(permissions);
  const out: string[] = [];
  for (const [key, label] of SHORT) {
    if (set.has(key) && !out.includes(label)) out.push(label);
  }
  // Unknown (future) keys still show up.
  for (const key of set) {
    if (!SHORT.some(([k]) => k === key) && !out.includes(key)) out.push(key);
  }
  return out;
}

/** Permissions the given assignments grant on one channel (unscoped assignments count for every channel). */
export function effectivePermissions(assignments: Assignment[], roles: Role[], channel: ChannelRef): Set<string> {
  const byId = new Map(roles.map((r) => [r.id, r]));
  const result = new Set<string>();
  for (const a of assignments) {
    if (a.channel && a.channel.id !== channel.id) continue;
    const role = byId.get(a.role.id);
    if (!role) continue;
    for (const p of role.permissions) result.add(p);
  }
  return result;
}

/** "Publisher, Editor (nur @kanal)" */
export function describeAssignments(assignments: Assignment[]): string {
  return assignments.map((a) => (a.channel ? `${a.role.name} (nur ${a.channel.display_name})` : a.role.name)).join(', ');
}
