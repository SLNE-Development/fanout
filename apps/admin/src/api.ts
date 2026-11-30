/**
 * Typed client for the Fanout Hub HTTP API (see docs/api.md). The admin UI authenticates with the
 * `fanout_session` cookie, so every request goes out with `credentials: 'same-origin'`.
 */

// ---------------------------------------------------------------------------------------------------------------
// Shared shapes

export type Platform = 'youtube' | 'tiktok' | 'instagram';
export const PLATFORMS: Platform[] = ['youtube', 'tiktok', 'instagram'];

export type UserRef = { id: string; name: string; email: string };
export type ChannelRef = { id: string; platform: Platform; display_name: string };

export type Me = {
  id: string;
  email: string;
  name: string;
  /** Global permission keys. */
  permissions: string[];
  /** Holds the built-in admin role globally. */
  is_admin: boolean;
  /** Channel id → effective permissions (global ∪ scoped). */
  channel_permissions: Record<string, string[]>;
};

// ---------------------------------------------------------------------------------------------------------------
// Admin shapes

export type Assignment = {
  id: string;
  role: { id: string; key: string; name: string };
  user_id: string | null;
  group_id: string | null;
  /** null = all channels */
  channel: ChannelRef | null;
};

export type User = {
  id: string;
  email: string;
  name: string;
  is_active: boolean;
  created_at: string;
  last_login_at: string | null;
  groups: { id: string; name: string }[];
  assignments: Assignment[];
};

export type Group = {
  id: string;
  name: string;
  description: string;
  members: UserRef[];
  assignments: Assignment[];
};

export type Role = {
  id: string;
  key: string;
  name: string;
  is_builtin: boolean;
  permissions: string[];
  assignment_count: number;
};

export type PermissionDef = { key: string; group: string; label: string };

export type ChannelStatus = 'connected' | 'expiring' | 'expired';

export type Channel = ChannelRef & {
  external_id: string;
  connected_by: UserRef | null;
  connected_at: string;
  token_expires_at: string | null;
  scopes: string[];
  status: ChannelStatus;
};

/** OAuth app of a platform. Client id, secret and configuration id are write-only: the API never returns them. */
export type PlatformApp = {
  platform: Platform;
  configured: boolean;
  /** Whether a Facebook Login for Business configuration id is stored (Instagram only). */
  has_config_id: boolean;
  redirect_uri: string;
  updated_at: string | null;
  updated_by: UserRef | null;
};
/** `config_id` (Facebook Login for Business configuration) is required for Instagram and rejected for the other platforms. */
export type PlatformAppInput = { client_id: string; client_secret: string; config_id?: string };

export type JobKind =
  | 'publish'
  | 'metrics_sync'
  | 'media_cleanup'
  | 'notify'
  | 'calendar_reminders'
  | 'first_comment'
  | 'comment_sync'
  | 'trend_sync'
  | 'ab_test';
export type JobStatus = 'queued' | 'running' | 'done' | 'failed';

export type Job = {
  id: string;
  kind: JobKind;
  status: JobStatus;
  run_at: string;
  attempts: number;
  last_error: string | null;
  updated_at: string;
  post: { id: string; title: string } | null;
  channel: ChannelRef | null;
};

export type SystemInfo = {
  version: string;
  db_bytes: number;
  media_bytes: number;
  asset_bytes: number;
  jobs: { queued: number; running: number; failed_24h: number };
};

export type AuditEntry = {
  id: number;
  at: string;
  actor: UserRef | null;
  action: string;
  target: string | null;
  detail: unknown;
  /** login session, personal token, agent token / MCP; null = system */
  actor_kind?: 'session' | 'human' | 'agent' | null;
  token_id?: string | null;
};

// ---------------------------------------------------------------------------------------------------------------
// Request bodies

export type CreateUserInput = { name: string; email: string; password: string; group_ids?: string[]; role_ids?: string[] };
export type UpdateUserInput = { name?: string; email?: string; password?: string; is_active?: boolean };
export type CreateGroupInput = { name: string; description?: string };
export type UpdateGroupInput = { name?: string; description?: string };
export type CreateAssignmentInput = { role_id: string; user_id?: string; group_id?: string; channel_id?: string };
export type CreateRoleInput = { key: string; name: string; permissions: string[] };
export type UpdateRoleInput = { name?: string; permissions?: string[] };

// ---------------------------------------------------------------------------------------------------------------
// Notifications (Discord & Slack webhooks)

export type WebhookEvent = 'post_published' | 'post_failed' | 'review_requested' | 'proposal_created' | 'reminder' | 'manual_task' | 'abtest_finished';
export type WebhookKind = 'discord' | 'slack';
export type DeliveryStatus = 'queued' | 'sent' | 'failed';

export type Webhook = {
  id: string;
  name: string;
  kind: WebhookKind;
  /** e.g. "discord.com/…" – the URL itself is write-only. */
  url_hint: string;
  events: WebhookEvent[];
  active: boolean;
  created_at: string;
  updated_at: string;
  last_status: DeliveryStatus | null;
  last_error: string | null;
  last_at: string | null;
};

export type Delivery = {
  id: string;
  event: WebhookEvent;
  status: DeliveryStatus;
  attempts: number;
  last_error: string | null;
  created_at: string;
  sent_at: string | null;
  next_attempt_at: string;
};

export type WebhookInput = { name: string; kind: WebhookKind; url: string; events?: WebhookEvent[]; active?: boolean };

// ---------------------------------------------------------------------------------------------------------------
// Transport

/** A non-2xx response. `message` is German and safe to show. */
export class ApiError extends Error {
  readonly status: number;
  readonly code: string;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
  }
}

let unauthorizedHandler: (() => void) | null = null;

/** Registers what happens when any request (except the login itself) comes back with 401. */
export function onUnauthorized(handler: () => void): void {
  unauthorizedHandler = handler;
}

type RequestOptions = { method?: string; body?: unknown; query?: Record<string, string | number | undefined | null>; skipAuthRedirect?: boolean };

async function request<T>(path: string, { method = 'GET', body, query, skipAuthRedirect = false }: RequestOptions = {}): Promise<T> {
  let url = path;
  if (query) {
    const params = new URLSearchParams();
    for (const [key, value] of Object.entries(query)) {
      if (value !== undefined && value !== null && value !== '') params.set(key, String(value));
    }
    const qs = params.toString();
    if (qs) url += `?${qs}`;
  }

  let response: Response;
  try {
    response = await fetch(url, {
      method,
      credentials: 'same-origin',
      headers: { Accept: 'application/json', ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}) },
      body: body !== undefined ? JSON.stringify(body) : undefined,
    });
  } catch {
    throw new ApiError(0, 'network', 'Der Hub ist nicht erreichbar. Bitte Verbindung prüfen.');
  }

  if (response.status === 401 && !skipAuthRedirect) unauthorizedHandler?.();

  if (!response.ok) {
    let code = 'internal';
    let message = `Unerwarteter Fehler (${response.status}).`;
    try {
      const data = (await response.json()) as { error?: { code?: string; message?: string } };
      if (data.error?.code) code = data.error.code;
      if (data.error?.message) message = data.error.message;
    } catch {
      // body was not JSON – keep the generic message
    }
    throw new ApiError(response.status, code, message);
  }

  if (response.status === 204) return undefined as T;
  const text = await response.text();
  return (text ? JSON.parse(text) : undefined) as T;
}

const enc = encodeURIComponent;

// ---------------------------------------------------------------------------------------------------------------
// Endpoints

export const api = {
  // Auth
  login: (email: string, password: string) =>
    request<{ token: string; user: Me }>('/api/auth/login', { method: 'POST', body: { email, password }, skipAuthRedirect: true }),
  logout: () => request<void>('/api/auth/logout', { method: 'POST', skipAuthRedirect: true }),
  me: () => request<Me>('/api/me'),
  health: () => request<{ status: string }>('/health', { skipAuthRedirect: true }),

  // Users
  users: () => request<User[]>('/api/admin/users'),
  createUser: (input: CreateUserInput) => request<User>('/api/admin/users', { method: 'POST', body: input }),
  updateUser: (id: string, input: UpdateUserInput) => request<User>(`/api/admin/users/${enc(id)}`, { method: 'PATCH', body: input }),
  setUserGroups: (id: string, groupIds: string[]) =>
    request<User>(`/api/admin/users/${enc(id)}/groups`, { method: 'PUT', body: { group_ids: groupIds } }),

  // Groups
  groups: () => request<Group[]>('/api/admin/groups'),
  createGroup: (input: CreateGroupInput) => request<Group>('/api/admin/groups', { method: 'POST', body: input }),
  updateGroup: (id: string, input: UpdateGroupInput) => request<Group>(`/api/admin/groups/${enc(id)}`, { method: 'PATCH', body: input }),
  deleteGroup: (id: string) => request<void>(`/api/admin/groups/${enc(id)}`, { method: 'DELETE' }),
  setGroupMembers: (id: string, userIds: string[]) =>
    request<Group>(`/api/admin/groups/${enc(id)}/members`, { method: 'PUT', body: { user_ids: userIds } }),

  // Role assignments
  createAssignment: (input: CreateAssignmentInput) => request<Assignment>('/api/admin/assignments', { method: 'POST', body: input }),
  deleteAssignment: (id: string) => request<void>(`/api/admin/assignments/${enc(id)}`, { method: 'DELETE' }),

  // Roles
  permissions: () => request<PermissionDef[]>('/api/admin/permissions'),
  roles: () => request<Role[]>('/api/admin/roles'),
  createRole: (input: CreateRoleInput) => request<Role>('/api/admin/roles', { method: 'POST', body: input }),
  updateRole: (id: string, input: UpdateRoleInput) => request<Role>(`/api/admin/roles/${enc(id)}`, { method: 'PATCH', body: input }),
  deleteRole: (id: string) => request<void>(`/api/admin/roles/${enc(id)}`, { method: 'DELETE' }),

  // Channels
  platforms: () => request<PlatformApp[]>('/api/admin/platforms'),
  savePlatformApp: (platform: Platform, input: PlatformAppInput) =>
    request<void>(`/api/admin/platforms/${enc(platform)}`, { method: 'PUT', body: input }),
  deletePlatformApp: (platform: Platform) => request<void>(`/api/admin/platforms/${enc(platform)}`, { method: 'DELETE' }),
  channels: () => request<Channel[]>('/api/admin/channels'),
  startOAuth: (platform: Platform) => request<{ url: string }>(`/api/admin/oauth/${enc(platform)}/start`, { method: 'POST' }),
  deleteChannel: (id: string) => request<void>(`/api/admin/channels/${enc(id)}`, { method: 'DELETE' }),

  // System
  system: () => request<SystemInfo>('/api/admin/system'),
  jobs: (status?: JobStatus) => request<Job[]>('/api/admin/jobs', { query: { status } }),
  retryJob: (id: string) => request<Job>(`/api/admin/jobs/${enc(id)}/retry`, { method: 'POST' }),
  audit: (params: { before_id?: number; limit?: number } = {}) => request<AuditEntry[]>('/api/admin/audit', { query: params }),

  // Notifications
  webhooks: () => request<Webhook[]>('/api/admin/webhooks'),
  webhookEvents: () => request<{ key: WebhookEvent; label: string }[]>('/api/admin/webhooks/events'),
  createWebhook: (input: WebhookInput) => request<Webhook>('/api/admin/webhooks', { method: 'POST', body: input }),
  updateWebhook: (id: string, input: Partial<WebhookInput>) => request<Webhook>(`/api/admin/webhooks/${enc(id)}`, { method: 'PATCH', body: input }),
  deleteWebhook: (id: string) => request<void>(`/api/admin/webhooks/${enc(id)}`, { method: 'DELETE' }),
  testWebhook: (id: string) => request<{ ok: true }>(`/api/admin/webhooks/${enc(id)}/test`, { method: 'POST' }),
  webhookDeliveries: (id: string) => request<Delivery[]>(`/api/admin/webhooks/${enc(id)}/deliveries`),
};

/** Query keys, kept in one place so mutations invalidate the right caches. */
export const keys = {
  me: ['me'] as const,
  health: ['health'] as const,
  users: ['users'] as const,
  groups: ['groups'] as const,
  roles: ['roles'] as const,
  permissions: ['permissions'] as const,
  platforms: ['platforms'] as const,
  channels: ['channels'] as const,
  system: ['system'] as const,
  jobs: (status: JobStatus | 'all') => ['jobs', status] as const,
  jobsAll: ['jobs'] as const,
  audit: (limit: number) => ['audit', 'recent', limit] as const,
  webhooks: ['webhooks'] as const,
  webhookEvents: ['webhook-events'] as const,
  deliveries: (id: string) => ['webhook-deliveries', id] as const,
  auditList: ['audit', 'list'] as const,
};

/** Message for any thrown value. */
export function errorMessage(error: unknown): string {
  if (error instanceof ApiError) return error.message;
  if (error instanceof Error) return error.message;
  return 'Unbekannter Fehler.';
}
