-- repos only some viewers may read. Kept apart from `repos` so ingest, index, activity and
-- maintenance can never pick one up.
create table if not exists private_repos (
    did              text        primary key,
    -- the knot whose did document named this repo when we took its lease
    knot             text        not null,
    lease_expires_at timestamptz,
    default_branch   text,
    -- moves whenever a sync is asked for, so one that started earlier can't mark the repo synced
    version          bigint      not null default 0,
    state            text        not null default 'pending',
    error_msg        text,
    retry_count      integer     not null default 0,
    retry_after_us   bigint,
    created_at       timestamptz not null default now(),
    updated_at       timestamptz not null default now()
);

create index if not exists idx_private_repos_sync_queue
    on private_repos (retry_after_us nulls first, updated_at)
    where state <> 'active';
