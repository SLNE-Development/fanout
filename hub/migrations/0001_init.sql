-- Fanout Hub schema. Needs PostgreSQL 18 (uuidv7()).

create table users (
    id            uuid primary key default uuidv7(),
    email         text not null unique,                -- stored lower-case
    name          text not null,
    password_hash text not null,
    is_active     boolean not null default true,
    created_at    timestamptz not null default now(),
    last_login_at timestamptz
);

create table sessions (
    token_hash bytea primary key,                      -- sha256 of the bearer token
    user_id    uuid not null references users (id) on delete cascade,
    created_at timestamptz not null default now(),
    expires_at timestamptz not null
);
create index sessions_user_idx on sessions (user_id);

create table groups (
    id          uuid primary key default uuidv7(),
    name        text not null unique,
    description text not null default '',
    created_at  timestamptz not null default now()
);

create table group_members (
    group_id uuid not null references groups (id) on delete cascade,
    user_id  uuid not null references users (id) on delete cascade,
    primary key (group_id, user_id)
);
create index group_members_user_idx on group_members (user_id);

create table roles (
    id         uuid primary key default uuidv7(),
    key        text not null unique,
    name       text not null,
    is_builtin boolean not null default false
);

create table role_permissions (
    role_id    uuid not null references roles (id) on delete cascade,
    permission text not null,
    primary key (role_id, permission)
);

-- A connected platform account. Disconnecting keeps the row (posts and metrics reference it) but wipes the tokens.
create table channels (
    id                 uuid primary key default uuidv7(),
    platform           text not null check (platform in ('youtube', 'tiktok', 'instagram')),
    external_id        text not null,
    display_name       text not null,
    access_token       bytea,                          -- AES-256-GCM, nonce prepended
    refresh_token      bytea,
    token_expires_at   timestamptz,
    refresh_expires_at timestamptz,
    scopes             text[] not null default '{}',
    connected_by       uuid references users (id) on delete set null,
    connected_at       timestamptz not null default now(),
    disconnected_at    timestamptz,
    unique (platform, external_id)
);

create table role_assignments (
    id         uuid primary key default uuidv7(),
    role_id    uuid not null references roles (id) on delete cascade,
    user_id    uuid references users (id) on delete cascade,
    group_id   uuid references groups (id) on delete cascade,
    channel_id uuid references channels (id) on delete cascade,   -- null = every channel
    check ((user_id is null) <> (group_id is null)),
    unique nulls not distinct (role_id, user_id, group_id, channel_id)
);
create index role_assignments_user_idx on role_assignments (user_id);
create index role_assignments_group_idx on role_assignments (group_id);

create table oauth_states (
    state      text primary key,
    platform   text not null,
    user_id    uuid not null references users (id) on delete cascade,
    created_at timestamptz not null default now()
);

create table media (
    id           uuid primary key default uuidv7(),
    filename     text not null,
    content_type text not null,
    size         bigint not null,
    duration_ms  integer,
    width        integer,
    height       integer,
    storage_key  text not null,
    uploaded_by  uuid references users (id) on delete set null,
    created_at   timestamptz not null default now(),
    deleted_at   timestamptz                           -- file removed from storage by the cleanup job
);

create table posts (
    id           uuid primary key default uuidv7(),
    title        text not null,
    description  text not null default '',
    campaign     text,
    status       text not null default 'draft' check (status in
                   ('draft', 'in_review', 'approved', 'scheduled', 'publishing', 'published', 'partially_failed', 'failed')),
    media_id     uuid references media (id) on delete set null,
    cover        jsonb,
    scheduled_at timestamptz,
    created_by   uuid not null references users (id),
    approved_by  uuid references users (id),
    created_at   timestamptz not null default now(),
    updated_at   timestamptz not null default now()
);
create index posts_campaign_idx on posts (campaign);

create table post_targets (
    id           uuid primary key default uuidv7(),
    post_id      uuid not null references posts (id) on delete cascade,
    channel_id   uuid not null references channels (id),
    options      jsonb not null default '{}',
    scheduled_at timestamptz,
    status       text not null default 'pending' check (status in
                   ('pending', 'scheduled', 'uploading', 'processing', 'published', 'failed')),
    remote_id    text,
    remote_url   text,
    error        text,
    published_at timestamptz,
    progress     jsonb not null default '{}',          -- platform state between attempts (publish id, container id …)
    unique (post_id, channel_id)
);
create index post_targets_channel_idx on post_targets (channel_id);

create table jobs (
    id           uuid primary key default uuidv7(),
    kind         text not null check (kind in ('publish', 'metrics_sync', 'media_cleanup')),
    status       text not null default 'queued' check (status in ('queued', 'running', 'done', 'failed')),
    run_at       timestamptz not null default now(),
    attempts     integer not null default 0,
    max_attempts integer not null default 5,
    last_error   text,
    post_id      uuid references posts (id) on delete cascade,
    target_id    uuid references post_targets (id) on delete cascade,
    created_at   timestamptz not null default now(),
    updated_at   timestamptz not null default now()
);
create index jobs_due_idx on jobs (run_at) where status = 'queued';

create table templates (
    id         uuid primary key default uuidv7(),
    kind       text not null check (kind in ('text', 'hashtags')),
    name       text not null,
    body       text not null,
    created_by uuid references users (id) on delete set null,
    updated_at timestamptz not null default now()
);

create table asset_folders (
    id         uuid primary key default uuidv7(),
    parent_id  uuid references asset_folders (id),
    name       text not null,
    created_at timestamptz not null default now(),
    unique nulls not distinct (parent_id, name)
);

create table assets (
    id           uuid primary key default uuidv7(),
    folder_id    uuid references asset_folders (id),
    name         text not null,
    kind         text not null check (kind in ('audio', 'image', 'video', 'font', 'other')),
    content_type text not null,
    size         bigint not null,
    duration_ms  integer,
    width        integer,
    height       integer,
    tags         text[] not null default '{}',
    license_note text not null default '',
    storage_key  text not null,
    uploaded_by  uuid not null references users (id),
    created_at   timestamptz not null default now()
);
create index assets_folder_idx on assets (folder_id);

create table metric_snapshots (
    id                  bigint generated always as identity primary key,
    target_id           uuid not null references post_targets (id) on delete cascade,
    at                  timestamptz not null default now(),
    views               bigint not null default 0,
    likes               bigint not null default 0,
    comments            bigint not null default 0,
    shares              bigint not null default 0,
    saves               bigint,
    reach               bigint,
    watch_time_minutes  double precision,
    avg_view_duration_s double precision
);
create index metric_snapshots_target_idx on metric_snapshots (target_id, at);

create table channel_snapshots (
    id         bigint generated always as identity primary key,
    channel_id uuid not null references channels (id) on delete cascade,
    at         timestamptz not null default now(),
    followers  bigint not null
);
create index channel_snapshots_channel_idx on channel_snapshots (channel_id, at);

create table audit_log (
    id       bigint generated always as identity primary key,
    at       timestamptz not null default now(),
    actor_id uuid references users (id) on delete set null,
    action   text not null,
    target   text,
    detail   jsonb not null default '{}'
);

-- Built-in roles. `admin` gets every permission in code, so it needs no rows here.
insert into roles (key, name, is_builtin) values
    ('admin', 'Admin', true),
    ('publisher', 'Publisher', true),
    ('editor', 'Editor', true),
    ('analyst', 'Analyst', true),
    ('viewer', 'Betrachter', true);

insert into role_permissions (role_id, permission)
select r.id, p.permission
from roles r
join (values
    ('publisher', 'post.view'), ('publisher', 'post.create'), ('publisher', 'post.edit.own'), ('publisher', 'post.edit.any'),
    ('publisher', 'post.submit'), ('publisher', 'post.approve'), ('publisher', 'post.publish'), ('publisher', 'post.visibility'),
    ('publisher', 'post.delete'), ('publisher', 'asset.view'), ('publisher', 'asset.upload'), ('publisher', 'asset.manage'),
    ('publisher', 'analytics.view'), ('publisher', 'analytics.export'), ('publisher', 'channel.view'),
    ('editor', 'post.view'), ('editor', 'post.create'), ('editor', 'post.edit.own'), ('editor', 'post.submit'),
    ('editor', 'asset.view'), ('editor', 'asset.upload'), ('editor', 'analytics.view'), ('editor', 'channel.view'),
    ('analyst', 'post.view'), ('analyst', 'asset.view'), ('analyst', 'analytics.view'), ('analyst', 'analytics.export'),
    ('analyst', 'channel.view'),
    ('viewer', 'post.view'), ('viewer', 'asset.view'), ('viewer', 'analytics.view'), ('viewer', 'channel.view')
) as p (role_key, permission) on p.role_key = r.key;

-- The first recurring jobs. Each run schedules its successor.
insert into jobs (kind, run_at) values ('metrics_sync', now() + interval '5 minutes'), ('media_cleanup', now() + interval '1 hour');
