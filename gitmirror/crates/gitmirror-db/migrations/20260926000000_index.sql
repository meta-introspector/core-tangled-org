alter table repos
    add column default_branch_commit text,
    add column indexed_commit        text,
    add column index_error           text,
    add column index_retry_count     integer not null default 0,
    add column index_retry_after_us  bigint;

create index if not exists idx_repos_index_queue
    on repos (index_retry_after_us nulls first, updated_at)
    where deleted_at is null and state = 'active'
      and default_branch_commit is distinct from indexed_commit;

create table if not exists repo_languages (
    did      text   not null references repos (did),
    language text   not null,
    size     bigint not null,
    primary key (did, language)
);
