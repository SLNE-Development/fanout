-- Collaboration (work package H2): timecode comments, series, calendar occasions, Discord/Slack webhooks with a
-- delivery log, and the shared editing project on posts.

-- Recurring formats. Cadence is JSON, see docs/api.md ("Series"); times are Europe/Berlin local time.
create table series (
    id          uuid primary key default uuidv7(),
    name        text not null,
    description text not null default '',
    cadence     jsonb not null,
    template_id uuid references templates (id) on delete set null,
    checklist   jsonb not null default '[]',               -- [{ "label": string }]
    color       text,                                      -- '#rrggbb'
    active      boolean not null default true,
    created_by  uuid references users (id) on delete set null,
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now()
);

create table series_channels (
    series_id  uuid not null references series (id) on delete cascade,
    channel_id uuid not null references channels (id) on delete cascade,
    primary key (series_id, channel_id)
);
create index series_channels_channel_idx on series_channels (channel_id);

-- The edit decision list (shape in docs/roadmap/ARCHITECTURE.md, opaque to the Hub) and the series episode.
alter table posts
    add column project  jsonb,
    add column series_id uuid references series (id) on delete set null,
    add column episode  integer check (episode > 0);
create index posts_series_idx on posts (series_id) where series_id is not null;

-- Review feedback on a post, optionally pinned to a position in the video. Replies are one level deep.
create table post_comments (
    id          uuid primary key default uuidv7(),
    post_id     uuid not null references posts (id) on delete cascade,
    parent_id   uuid references post_comments (id) on delete cascade,
    author_id   uuid references users (id) on delete set null,
    body        text not null,
    timecode_ms integer check (timecode_ms >= 0),
    resolved_at timestamptz,
    resolved_by uuid references users (id) on delete set null,
    created_at  timestamptz not null default now(),
    edited_at   timestamptz
);
create index post_comments_post_idx on post_comments (post_id, created_at);

-- Occasions on the planning calendar. Public holidays are computed in code and never stored here.
create table calendar_events (
    id                   uuid primary key default uuidv7(),
    title                text not null,
    description          text not null default '',
    kind                 text not null check (kind in ('holiday', 'event', 'campaign', 'reminder')),
    starts_on            date not null,
    ends_on              date,
    channel_id           uuid references channels (id) on delete cascade,
    series_id            uuid references series (id) on delete cascade,
    reminder_days_before integer check (reminder_days_before between 0 and 365),
    reminded_at          timestamptz,                    -- reminder sent for the current starts_on / lead time
    created_by           uuid references users (id) on delete set null,
    created_at           timestamptz not null default now(),
    updated_at           timestamptz not null default now(),
    check (ends_on is null or ends_on >= starts_on)
);
create index calendar_events_range_idx on calendar_events (starts_on, ends_on);

-- Discord / Slack incoming webhooks. The URL is a secret (it alone allows posting) and is stored encrypted with
-- TOKEN_ENC_KEY (AES-GCM, nonce || ciphertext); the API only ever returns `url_hint`.
create table webhooks (
    id         uuid primary key default uuidv7(),
    name       text not null,
    kind       text not null check (kind in ('discord', 'slack')),
    url_enc    bytea not null,
    url_hint   text not null,
    events     text[] not null default '{}',
    active     boolean not null default true,
    created_by uuid references users (id) on delete set null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

-- One row per (event, webhook): the notification log and the delivery queue at the same time.
create table notification_log (
    id              uuid primary key default uuidv7(),
    webhook_id      uuid not null references webhooks (id) on delete cascade,
    event           text not null,
    payload         jsonb not null,
    status          text not null default 'queued' check (status in ('queued', 'sent', 'failed')),
    attempts        integer not null default 0,
    next_attempt_at timestamptz not null default now(),
    last_error      text,
    created_at      timestamptz not null default now(),
    sent_at         timestamptz
);
create index notification_log_due_idx on notification_log (next_attempt_at) where status = 'queued';
create index notification_log_webhook_idx on notification_log (webhook_id, created_at desc);

-- New job kinds: `notify` delivers queued notifications, `calendar_reminders` runs hourly.
alter table jobs drop constraint jobs_kind_check;
alter table jobs add constraint jobs_kind_check check (kind in ('publish', 'metrics_sync', 'media_cleanup', 'notify', 'calendar_reminders'));
insert into jobs (kind, run_at) values ('calendar_reminders', now() + interval '10 minutes');

-- Series and calendar entries are planning work: publishers and editors may manage them.
insert into role_permissions (role_id, permission)
select r.id, 'planning.manage' from roles r where r.key in ('publisher', 'editor')
on conflict do nothing;
