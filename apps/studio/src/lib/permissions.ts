import type { Me, Post } from './hub';

export type Permission =
  | 'post.view'
  | 'post.create'
  | 'post.edit.own'
  | 'post.edit.any'
  | 'post.submit'
  | 'post.approve'
  | 'post.publish'
  | 'post.visibility'
  | 'post.delete'
  | 'asset.view'
  | 'asset.upload'
  | 'asset.manage'
  | 'analytics.view'
  | 'analytics.export'
  | 'abtest.manage'
  | 'comment.view'
  | 'comment.moderate'
  | 'trend.view'
  | 'trend.manage'
  | 'planning.manage'
  | 'channel.view'
  | 'channel.manage'
  | 'admin.access'
  | 'user.manage'
  | 'role.manage'
  | 'audit.view';

/** Global permission. */
export function can(me: Me, perm: Permission): boolean {
  return me.permissions.includes(perm);
}

/** Effective permission on one channel (`channel_permissions` already contains global ∪ scoped). */
export function canOnChannel(me: Me, perm: Permission, channelId: string): boolean {
  const scoped = me.channel_permissions[channelId];
  return me.permissions.includes(perm) || (scoped ? scoped.includes(perm) : false);
}

/** Global or on at least one channel. */
export function canAnywhere(me: Me, perm: Permission): boolean {
  return can(me, perm) || Object.values(me.channel_permissions).some((perms) => perms.includes(perm));
}

/** On every given channel; with no channels the global permission (or any channel) decides. */
export function canOnAll(me: Me, perm: Permission, channelIds: string[]): boolean {
  if (channelIds.length === 0) return canAnywhere(me, perm);
  return channelIds.every((id) => canOnChannel(me, perm, id));
}

export function canEditPost(me: Me, post: Post): boolean {
  const channels = post.targets.map((t) => t.channel.id);
  if (canOnAll(me, 'post.edit.any', channels)) return true;
  return post.created_by.id === me.id && canOnAll(me, 'post.edit.own', channels);
}

export const PERMISSION_LABELS: Record<Permission, string> = {
  'post.view': 'Posts ansehen',
  'post.create': 'Posts anlegen',
  'post.edit.own': 'Eigene Posts bearbeiten',
  'post.edit.any': 'Alle Posts bearbeiten',
  'post.submit': 'Zur Freigabe einreichen',
  'post.approve': 'Freigeben und ablehnen',
  'post.publish': 'Planen und veröffentlichen',
  'post.visibility': 'YouTube-Sichtbarkeit ändern',
  'post.delete': 'Posts löschen',
  'asset.view': 'Assets ansehen',
  'asset.upload': 'Assets hochladen',
  'asset.manage': 'Assets verwalten',
  'analytics.view': 'Analytics ansehen',
  'analytics.export': 'Analytics exportieren',
  'abtest.manage': 'Titel-Tests starten',
  'comment.view': 'Kommentare der Plattformen lesen',
  'comment.moderate': 'Kommentare beantworten und moderieren',
  'trend.view': 'Trends ansehen',
  'trend.manage': 'Trend-Listen verwalten',
  'planning.manage': 'Serien und Anlässe planen',
  'channel.view': 'Kanäle ansehen',
  'channel.manage': 'Kanäle verbinden',
  'admin.access': 'Admin-Bereich',
  'user.manage': 'Benutzer verwalten',
  'role.manage': 'Rollen verwalten',
  'audit.view': 'System und Audit-Log',
};

export const PERMISSION_GROUPS: { label: string; keys: Permission[] }[] = [
  {
    label: 'Posts',
    keys: ['post.view', 'post.create', 'post.edit.own', 'post.edit.any', 'post.submit', 'post.approve', 'post.publish', 'post.visibility', 'post.delete'],
  },
  { label: 'Assets', keys: ['asset.view', 'asset.upload', 'asset.manage'] },
  { label: 'Analytics', keys: ['analytics.view', 'analytics.export', 'abtest.manage'] },
  { label: 'Community & Planung', keys: ['comment.view', 'comment.moderate', 'trend.view', 'trend.manage', 'planning.manage'] },
  { label: 'Kanäle', keys: ['channel.view', 'channel.manage'] },
  { label: 'Admin', keys: ['admin.access', 'user.manage', 'role.manage', 'audit.view'] },
];
