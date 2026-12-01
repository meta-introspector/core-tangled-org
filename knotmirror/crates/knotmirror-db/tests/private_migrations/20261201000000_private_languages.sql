-- languages of private repos, kept out of repo_languages so listIndexedLanguages can't list them.
-- a row goes with its repo, however the repo is dropped
alter table private_repos
    add column head_commit          text,
    add column indexed_commit       text,
    add column index_error          text,
    add column index_retry_count    integer not null default 0,
    add column index_retry_after_us bigint;

create index if not exists idx_private_repos_index_queue
    on private_repos (index_retry_after_us nulls first, updated_at)
    where state = 'active' and head_commit is distinct from indexed_commit;

create table if not exists private_repo_languages (
    did      text   not null references private_repos (did) on delete cascade,
    language text   not null,
    size     bigint not null,
    primary key (did, language)
);
