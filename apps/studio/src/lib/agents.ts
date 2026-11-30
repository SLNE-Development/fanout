/**
 * API tokens, proposals (approval gate) and the "Claude verbinden" setup – docs/api.md "Agents & automation".
 */
import { invoke } from '@tauri-apps/api/core';
import { request, withQuery } from './hub';

export type TokenKind = 'human' | 'agent';

export type ApiToken = {
  id: string;
  name: string;
  kind: TokenKind;
  /** Permission keys; null = everything the user may do. */
  scopes: string[] | null;
  created_at: string;
  expires_at: string | null;
  last_used_at: string | null;
  /** Name of the MCP client for connections made via OAuth (claude.ai, Claude Desktop, CLI login). */
  oauth_client: string | null;
};

export type NewToken = { name: string; kind: TokenKind; scopes?: string[]; expires_at?: string };

export type ProposalStatus = 'pending' | 'approved' | 'rejected' | 'expired' | 'failed';

export type Proposal = {
  id: string;
  command: string;
  input: Record<string, unknown>;
  summary: string;
  reason: string | null;
  requested_by: string;
  requested_by_name: string | null;
  token_id: string | null;
  status: ProposalStatus;
  decided_by: string | null;
  decided_by_name: string | null;
  decided_at: string | null;
  decision_note: string | null;
  result: unknown;
  error: string | null;
  created_at: string;
  expires_at: string;
};

export type ClaudeSetup = {
  /** The `fanout` CLI Claude starts: the copy shipped with the Studio, else one on PATH. */
  cli_path: string | null;
  /** `cli_path` is the copy shipped with Fanout Studio. */
  cli_bundled: boolean;
  desktop_config_path: string | null;
  desktop_entry: { command: string; args: string[] } | null;
  desktop_up_to_date: boolean;
  claude_code_command: string;
};

export type InstallReport = {
  config_path: string;
  backup_path: string | null;
  diff: string;
  changed: boolean;
  created: boolean;
  restart_needed: boolean;
};

export const agents = {
  tokens: () => request<ApiToken[]>('GET', '/api/me/tokens'),
  createToken: (input: NewToken) => request<ApiToken & { token: string }>('POST', '/api/me/tokens', input),
  revokeToken: (id: string) => request<null>('DELETE', `/api/me/tokens/${id}`),

  proposals: (query: { status?: ProposalStatus; mine?: boolean } = {}) =>
    request<Proposal[]>('GET', withQuery('/api/proposals', { status: query.status, mine: query.mine ? 'true' : undefined })),
  approveProposal: (id: string, note?: string) => request<Proposal>('POST', `/api/proposals/${id}/approve`, note ? { note } : {}),
  rejectProposal: (id: string, note?: string) => request<Proposal>('POST', `/api/proposals/${id}/reject`, note ? { note } : {}),

  claudeSetup: () => invoke<ClaudeSetup>('claude_setup_status'),
  installClaudeDesktop: (dryRun: boolean) => invoke<InstallReport>('claude_desktop_install', { dryRun }),
};

export const agentKeys = {
  tokens: ['api-tokens'] as const,
  proposals: (params: object = {}) => ['proposals', params] as const,
  allProposals: ['proposals'] as const,
  claudeSetup: ['claude-setup'] as const,
};

/** German names of the commands a proposal can carry (the summary already says what it does). */
export const COMMAND_LABELS: Record<string, string> = {
  'post.approve': 'Freigeben',
  'post.schedule': 'Planen',
  'post.publish_now': 'Sofort veröffentlichen',
  'post.unschedule': 'Planung aufheben',
  'post.delete': 'Post löschen',
  'post.update': 'Post ändern',
  'asset.delete': 'Asset löschen',
  'template.delete': 'Vorlage löschen',
};

export const PROPOSAL_STATUS_LABELS: Record<ProposalStatus, string> = {
  pending: 'Wartet',
  approved: 'Freigegeben',
  rejected: 'Abgelehnt',
  expired: 'Abgelaufen',
  failed: 'Fehlgeschlagen',
};
