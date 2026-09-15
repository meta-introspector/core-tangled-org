create table if not exists hydrant_cursor (
    id            smallint primary key check (id = 0),
    last_event_id bigint   not null
);

create table if not exists repos (
    -- at://<did>/org.tangled.git.refs/self
    did            text        primary key,
    refs_cid       text        not null,
    default_branch text        not null,
    refs           bytea       not null,

    -- git sync state
    state          text        not null default 'pending',
    error_msg      text,
    retry_count    integer     not null default 0,
    retry_after_us bigint,

    created_at     timestamptz not null default now(),
    updated_at     timestamptz not null default now(),
    -- set when the record is deleted or the account goes inactive
    deleted_at     timestamptz
);

create index if not exists idx_repos_updated_at on repos (updated_at desc);

create index if not exists idx_repos_sync_queue
    on repos (retry_after_us nulls first, updated_at)
    where deleted_at is null and state <> 'active';
