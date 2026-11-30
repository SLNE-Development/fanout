-- Chunked, resumable uploads (POST /api/uploads): one S3 multipart upload per session, parts arrive as separate
-- requests (each well below proxy timeouts and size limits). On completion the media/asset row `target_id` is
-- created. Open sessions past `expires_at` are aborted by the media_cleanup job.
create table upload_sessions (
    id             uuid primary key default uuidv7(),
    owner_id       uuid not null references users (id) on delete cascade,
    kind           text not null check (kind in ('media', 'asset')),
    target_id      uuid not null,                     -- id of the media/asset row created on completion
    storage_key    text not null,
    multipart_id   text not null,
    filename       text not null,
    content_type   text not null,
    total_size     bigint not null check (total_size > 0),
    part_size      integer not null check (part_size > 0),
    meta           jsonb not null default '{}',       -- duration_ms, width, height, folder_id, tags, license_note
    parts          jsonb not null default '{}',       -- { "<part number>": { "etag": text, "size": bigint } }
    received_bytes bigint not null default 0,
    status         text not null default 'open' check (status in ('open', 'completed')),
    created_at     timestamptz not null default now(),
    expires_at     timestamptz not null
);
create index upload_sessions_owner_idx on upload_sessions (owner_id);
create index upload_sessions_expires_idx on upload_sessions (expires_at);
