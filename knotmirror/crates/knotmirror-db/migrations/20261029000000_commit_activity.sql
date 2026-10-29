alter table repos
    add column activity_synced_at      timestamptz,
    add column activity_tips           text[]  not null default '{}',
    add column activity_error          text,
    add column activity_retry_count    integer not null default 0,
    add column activity_retry_after_us bigint;

-- only mark_synced moves updated_at on an active repo, and a null activity_synced_at is the backfill
create index if not exists idx_repos_activity_queue
    on repos (activity_retry_after_us nulls first, updated_at)
    where deleted_at is null and state = 'active'
      and activity_synced_at is distinct from updated_at;

-- one row per oid across every repo, which keeps forks from counting a commit twice
create table if not exists seen_commits (
    oid   bytea primary key,
    month date  not null
);

create index if not exists idx_seen_commits_month on seen_commits (month);

create table if not exists commit_counts (
    committer text   not null,
    month     date   not null,
    commits   bigint not null check (commits >= 0),
    primary key (committer, month)
);
