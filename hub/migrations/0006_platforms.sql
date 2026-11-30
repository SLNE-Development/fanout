-- Hub platforms (H3): image media, galleries (Instagram image/carousel posts, TikTok photo posts), YouTube
-- community reminders, first comments, comment inbox, title/thumbnail A/B tests, trend radar, ideas.

-- Job kinds are no longer a fixed list here: several migrations add kinds, and rewriting the list in each
-- one would drop the kinds of the others. The scheduler rejects unknown kinds itself.
alter table jobs drop constraint if exists jobs_kind_check;
alter table jobs add constraint jobs_kind_format check (kind ~ '^[a-z_]+$');
-- Jobs that work on something other than a post target (an A/B test, a channel) point to it here.
alter table jobs add column if not exists ref_id uuid;
create index if not exists jobs_ref_idx on jobs (ref_id) where ref_id is not null;

-- 'manual': the platform has no API for it (YouTube community posts); a person posts it and marks it done.
alter table post_targets drop constraint if exists post_targets_status_check;
alter table post_targets add constraint post_targets_status_check check (status in
    ('pending', 'scheduled', 'uploading', 'processing', 'manual', 'published', 'failed'));

-- video: one video (posts.media_id). gallery: ordered images and/or videos (post_media_items).
-- youtube_community: text, optional images and poll options, posted by hand at the planned time.
alter table posts add column kind text not null default 'video'
    check (kind in ('video', 'gallery', 'youtube_community'));

create table post_media_items (
    post_id  uuid not null references posts (id) on delete cascade,
    position integer not null check (position >= 0),
    media_id uuid not null references media (id),
    alt_text text not null default '',
    primary key (post_id, position)
);
create index post_media_items_media_idx on post_media_items (media_id);

-- Reminder for something only a person can do on the platform (YouTube community posts).
create table manual_tasks (
    id          uuid primary key default uuidv7(),
    kind        text not null check (kind in ('youtube_community')),
    post_id     uuid not null references posts (id) on delete cascade,
    target_id   uuid not null unique references post_targets (id) on delete cascade,
    channel_id  uuid not null references channels (id) on delete cascade,
    title       text not null,
    payload     jsonb not null default '{}',      -- prepared content: text, image media ids, poll options
    deep_link   text not null,
    status      text not null default 'open' check (status in ('open', 'done', 'dismissed')),
    due_at      timestamptz not null,
    created_at  timestamptz not null default now(),
    done_at     timestamptz,
    done_by     uuid references users (id) on delete set null
);
create index manual_tasks_open_idx on manual_tasks (due_at) where status = 'open';

-- Comment inbox: top-level comments on the channels' content (YouTube, Instagram). Only what the inbox shows.
create table comments (
    id              uuid primary key default uuidv7(),
    channel_id      uuid not null references channels (id) on delete cascade,
    remote_id       text not null,                -- platform comment (thread) id
    remote_media_id text not null,                -- video / media the comment belongs to
    target_id       uuid references post_targets (id) on delete set null,
    author_name     text not null default '',
    text            text not null default '',
    like_count      bigint not null default 0,
    reply_count     bigint not null default 0,
    published_at    timestamptz not null,
    answered        boolean not null default false, -- the channel itself replied
    hidden          boolean not null default false,
    done_at         timestamptz,
    done_by         uuid references users (id) on delete set null,
    sentiment       text check (sentiment in ('positive', 'neutral', 'negative', 'question')),
    sentiment_at    timestamptz,
    synced_at       timestamptz not null default now(),
    unique (channel_id, remote_id)
);
create index comments_inbox_idx on comments (published_at desc);
create index comments_target_idx on comments (target_id);

-- Own title/thumbnail rotation on a published YouTube video (YouTube "Test & Compare" has no API).
create table ab_tests (
    id               uuid primary key default uuidv7(),
    target_id        uuid not null references post_targets (id) on delete cascade,
    channel_id       uuid not null references channels (id) on delete cascade,
    video_id         text not null,
    status           text not null default 'planned' check (status in ('planned', 'running', 'finished', 'cancelled', 'failed')),
    rotation_minutes integer not null check (rotation_minutes between 60 and 10080),
    duration_hours   integer not null check (duration_hours between 2 and 720),
    start_at         timestamptz not null,
    ends_at          timestamptz not null,
    current_variant  integer,
    winner_variant   integer,
    clear_winner     boolean,
    error            text,
    created_by       uuid references users (id) on delete set null,
    created_at       timestamptz not null default now(),
    finished_at      timestamptz
);
create index ab_tests_target_idx on ab_tests (target_id);
-- At most one test per video at a time.
create unique index ab_tests_active_idx on ab_tests (target_id) where status in ('planned', 'running');

create table ab_test_variants (
    test_id            uuid not null references ab_tests (id) on delete cascade,
    position           integer not null check (position between 0 and 2),
    title              text,
    thumbnail_media_id uuid references media (id),
    primary key (test_id, position)
);

-- One rotation window: which variant was live and the view counter at its start and end.
create table ab_test_windows (
    id          bigint generated always as identity primary key,
    test_id     uuid not null references ab_tests (id) on delete cascade,
    position    integer not null,
    started_at  timestamptz not null,
    ended_at    timestamptz,
    views_start bigint not null,
    views_end   bigint
);
create index ab_test_windows_test_idx on ab_test_windows (test_id, started_at);

-- Trend radar: niche keyword watchlists, YouTube video samples per sync run, terms derived from them.
create table trend_watchlists (
    id          uuid primary key default uuidv7(),
    name        text not null,
    keywords    text[] not null default '{}',
    region_code text not null default 'DE',
    category_id text,                             -- YouTube video category for the charts, null = all
    created_by  uuid references users (id) on delete set null,
    created_at  timestamptz not null default now(),
    last_search_at timestamptz
);

create table trend_videos (
    id            bigint generated always as identity primary key,
    run_at        timestamptz not null,
    scope         text not null,                  -- 'chart:DE:0' or 'search:<watchlist id>:<keyword>'
    video_id      text not null,
    title         text not null,
    channel_title text not null default '',
    tags          text[] not null default '{}',
    views         bigint not null default 0,
    published_at  timestamptz,
    rank          integer not null
);
create index trend_videos_scope_idx on trend_videos (scope, run_at desc);

create table trend_terms (
    id       bigint generated always as identity primary key,
    run_at   timestamptz not null,
    scope    text not null,
    term     text not null,
    videos   integer not null,
    velocity double precision not null            -- summed views per hour since publishing of the videos using it
);
create index trend_terms_scope_idx on trend_terms (scope, run_at desc);

create table ideas (
    id          uuid primary key default uuidv7(),
    title       text not null,
    note        text not null default '',
    source_link text,
    created_by  uuid references users (id) on delete set null,
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now()
);

-- Platform quota the Hub spends on its own and manual sync triggers, for rolling budgets (kept 7 days).
create table quota_log (
    id         bigint generated always as identity primary key,
    at         timestamptz not null default now(),
    kind       text not null,                     -- youtube_search, youtube_comments, instagram_comments, youtube_abtest, *_manual_sync
    channel_id uuid references channels (id) on delete cascade,
    units      integer not null
);
create index quota_log_kind_idx on quota_log (kind, at desc);

-- Recurring jobs of this migration; each run plans its successor.
insert into jobs (kind, run_at) values
    ('comment_sync', now() + interval '10 minutes'),
    ('trend_sync', now() + interval '15 minutes');

-- New permissions for the built-in roles (admin has all of them in code).
insert into role_permissions (role_id, permission)
select r.id, p.permission
from roles r
join (values
    ('publisher', 'comment.view'), ('publisher', 'comment.moderate'), ('publisher', 'abtest.manage'),
    ('publisher', 'trend.view'), ('publisher', 'trend.manage'),
    ('editor', 'comment.view'), ('editor', 'comment.moderate'), ('editor', 'trend.view'),
    ('analyst', 'comment.view'), ('analyst', 'trend.view'),
    ('viewer', 'comment.view')
) as p (role_key, permission) on p.role_key = r.key
on conflict do nothing;
