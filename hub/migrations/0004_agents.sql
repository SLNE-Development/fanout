-- Agents & commands: personal access tokens, the OAuth 2.1 server for MCP connectors and approval proposals.

-- Clients registered through OAuth dynamic client registration (public clients, PKCE only).
create table oauth_clients (
    id            uuid primary key default uuidv7(),
    client_id     text not null unique,
    name          text not null,
    redirect_uris text[] not null,
    created_at    timestamptz not null default now()
);

-- Personal access tokens and the access tokens issued to OAuth (MCP) clients. Only hashes are stored.
create table api_tokens (
    id                 uuid primary key default uuidv7(),
    user_id            uuid not null references users (id) on delete cascade,
    name               text not null,
    kind               text not null check (kind in ('human', 'agent')),
    token_hash         bytea not null unique,                -- sha256 of the bearer token
    scopes             text[],                               -- null = everything the user may do
    expires_at         timestamptz,                          -- null = never
    last_used_at       timestamptz,
    created_at         timestamptz not null default now(),
    oauth_client_id    uuid references oauth_clients (id) on delete cascade,
    refresh_hash       bytea unique,                         -- OAuth refresh token (sha256), rotated on use
    refresh_expires_at timestamptz
);
create index api_tokens_user_idx on api_tokens (user_id);

-- Authorization codes (single use, 10 minutes).
create table oauth_codes (
    code_hash      bytea primary key,
    client_id      uuid not null references oauth_clients (id) on delete cascade,
    user_id        uuid not null references users (id) on delete cascade,
    redirect_uri   text not null,
    code_challenge text not null,
    scopes         text[],
    resource       text,
    expires_at     timestamptz not null,
    created_at     timestamptz not null default now()
);

-- Commands an agent asked for that need a human's approval before they run.
create table proposals (
    id            uuid primary key default uuidv7(),
    command       text not null,
    input         jsonb not null default '{}',
    summary       text not null,
    reason        text,
    requested_by  uuid not null references users (id) on delete cascade,
    token_id      uuid references api_tokens (id) on delete set null,
    via_token     boolean not null default false,             -- requested with a token: revoking it voids the proposal
    status        text not null default 'pending' check (status in ('pending', 'approved', 'rejected', 'expired', 'failed')),
    decided_by    uuid references users (id) on delete set null,
    decided_at    timestamptz,
    decision_note text,
    result        jsonb,
    error         text,
    created_at    timestamptz not null default now(),
    expires_at    timestamptz not null default now() + interval '7 days'
);
create index proposals_status_idx on proposals (status, created_at);
create index proposals_requested_by_idx on proposals (requested_by);

-- Who acted: a browser/Studio session, a personal token or an agent (MCP, agent token).
alter table audit_log add column actor_kind text check (actor_kind in ('session', 'human', 'agent'));
alter table audit_log add column token_id uuid;
