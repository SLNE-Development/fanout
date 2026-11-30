/** German labels for codes the Hub returns (job kinds, audit actions, OAuth errors, permissions). */
import type { BadgeTone } from '@fanout/ui/components/badge';
import type { JobKind, JobStatus } from './api';

export const JOB_KIND: Record<JobKind, string> = {
  publish: 'Veröffentlichen',
  metrics_sync: 'Statistiken abrufen',
  media_cleanup: 'Medien aufräumen',
  notify: 'Benachrichtigungen senden',
  calendar_reminders: 'Termin-Erinnerungen',
  first_comment: 'Ersten Kommentar posten',
  comment_sync: 'Kommentare abrufen',
  trend_sync: 'Trends abrufen',
  ab_test: 'Titel-/Thumbnail-Test',
};

export function jobKindLabel(kind: string): string {
  return JOB_KIND[kind as JobKind] ?? kind;
}

/** One label per status – used for the badge and the filter alike. Running is in progress, not a warning. */
export const JOB_STATUS: Record<JobStatus, { label: string; tone: BadgeTone }> = {
  queued: { label: 'Wartet', tone: 'muted' },
  running: { label: 'Läuft', tone: 'accent' },
  done: { label: 'Fertig', tone: 'success' },
  failed: { label: 'Fehlgeschlagen', tone: 'danger' },
};

const AUDIT_ACTION: Record<string, string> = {
  'user.create': 'Benutzer angelegt',
  'user.update': 'Benutzer geändert',
  'user.groups': 'Gruppen eines Benutzers geändert',
  'group.create': 'Gruppe angelegt',
  'group.update': 'Gruppe geändert',
  'group.delete': 'Gruppe gelöscht',
  'group.members': 'Gruppenmitglieder geändert',
  'assignment.create': 'Rolle zugewiesen',
  'assignment.delete': 'Rollenzuweisung entfernt',
  'role.create': 'Rolle angelegt',
  'role.update': 'Rolle geändert',
  'role.delete': 'Rolle gelöscht',
  'channel.connect': 'Kanal verbunden',
  'channel.disconnect': 'Kanal getrennt',
  'platform_app.save': 'App-Zugangsdaten hinterlegt',
  'platform_app.delete': 'App-Zugangsdaten entfernt',
  'post.create': 'Post angelegt',
  'post.delete': 'Post gelöscht',
  'post.submit': 'Post zur Freigabe eingereicht',
  'post.approve': 'Post freigegeben',
  'post.reject': 'Post zurückgewiesen',
  'post.schedule': 'Post geplant',
  'post.unschedule': 'Planung aufgehoben',
  'target.published': 'Veröffentlicht',
  'target.retry': 'Veröffentlichung erneut angestoßen',
  'target.visibility': 'Sichtbarkeit geändert',
  'asset.delete': 'Asset gelöscht',
  'job.retry': 'Job erneut gestartet',
  'target.thumbnail': 'Thumbnail gesetzt',
  'manual_task.created': 'Aufgabe zum Posten von Hand erstellt',
  'manual_task.done': 'Von Hand gepostet',
  'manual_task.dismiss': 'Aufgabe verworfen',
  'comment.reply': 'Kommentar beantwortet',
  'comment.hide': 'Kommentar ausgeblendet',
  'comment.delete': 'Kommentar gelöscht',
  'abtest.create': 'Titel-Test gestartet',
  'abtest.cancel': 'Titel-Test abgebrochen',
  'abtest.finished': 'Titel-Test beendet',
  'idea.delete': 'Idee gelöscht',
  'series.create': 'Serie angelegt',
  'series.delete': 'Serie gelöscht',
  'webhook.create': 'Webhook angelegt',
  'webhook.update': 'Webhook geändert',
  'webhook.delete': 'Webhook gelöscht',
  'token.create': 'Zugangstoken erstellt',
  'token.revoke': 'Zugangstoken widerrufen',
  'oauth.authorize': 'Assistent verbunden',
  'proposal.create': 'Vorschlag eines Assistenten',
  'proposal.approve': 'Vorschlag angenommen',
  'proposal.reject': 'Vorschlag abgelehnt',
  'proposal.failed': 'Vorschlag gescheitert',
};

/** German label of an audit action ("Post geplant"); unknown (future) codes are shown as they are. */
export function auditActionLabel(action: string): string {
  return AUDIT_ACTION[action] ?? action;
}

const OAUTH_ERROR: Record<string, string> = {
  access_denied: 'Die Freigabe wurde abgebrochen oder abgelehnt. Starte das Verbinden erneut und bestätige die angefragten Rechte.',
  user_denied: 'Die Freigabe wurde abgebrochen oder abgelehnt. Starte das Verbinden erneut und bestätige die angefragten Rechte.',
  consent_required: 'Die Freigabe wurde nicht bestätigt. Starte das Verbinden erneut.',
  login_required: 'Du warst bei der Plattform nicht angemeldet. Melde dich dort an und starte das Verbinden erneut.',
  invalid_scope: 'Die App fragt Rechte an, die die Plattform nicht erlaubt. Prüfe die Einstellungen der App in der Entwicklerkonsole.',
  invalid_client: 'Die Plattform kennt die hinterlegte App nicht. Prüfe Client-ID und Secret.',
  unauthorized_client: 'Die App darf diese Anmeldung nicht verwenden. Prüfe die Einstellungen der App in der Entwicklerkonsole.',
  redirect_uri_mismatch: 'Die Redirect-URI stimmt nicht mit der in der App eingetragenen überein. Kopiere sie erneut in die Entwicklerkonsole.',
  invalid_request: 'Die Plattform hat die Anfrage abgelehnt. Prüfe die Einstellungen der App und versuche es erneut.',
  server_error: 'Bei der Plattform ist ein Fehler aufgetreten. Versuche es später erneut.',
  temporarily_unavailable: 'Die Plattform ist gerade nicht erreichbar. Versuche es später erneut.',
};

/**
 * The Hub reports OAuth failures as German text, sometimes ending in the platform's raw code
 * ("YouTube hat die Verbindung abgelehnt: access_denied"). Replaces such codes with a sentence.
 */
export function oauthErrorText(raw: string): string {
  const trimmed = raw.trim();
  const direct = OAUTH_ERROR[trimmed];
  if (direct) return direct;
  const match = /^(.*?):\s*([a-z_]+)$/.exec(trimmed);
  const code = match?.[2];
  const sentence = code ? OAUTH_ERROR[code] : undefined;
  if (match && sentence) return `${match[1]}. ${sentence}`;
  return trimmed;
}

/** Plain names for the permissions the admin UI mentions. */
export const PERM_LABEL: Record<string, string> = {
  'admin.access': 'Hub-Administration',
  'user.manage': 'Benutzer verwalten',
  'role.manage': 'Rollen verwalten',
  'channel.manage': 'Kanäle verwalten',
  'audit.view': 'Audit-Log ansehen',
  'integration.manage': 'Integrationen verwalten',
};

/** Fallback names for notification events (the Hub also sends German labels). */
export const WEBHOOK_EVENT_LABEL: Record<string, string> = {
  post_published: 'Post veröffentlicht',
  post_failed: 'Veröffentlichen fehlgeschlagen',
  review_requested: 'Freigabe angefragt',
  proposal_created: 'Vorschlag eines Assistenten',
  reminder: 'Erinnerung an einen Anlass',
  manual_task: 'Community-Beitrag von Hand posten',
  abtest_finished: 'Titel-Test beendet',
};

export function permLabel(key: string): string {
  return PERM_LABEL[key] ?? key;
}
