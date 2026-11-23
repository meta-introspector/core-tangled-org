create table if not exists commit_repos (
    oid      bytea not null references seen_commits (oid) on delete cascade,
    repo_did text  not null,
    primary key (oid, repo_did)
);

insert into commit_repos (oid, repo_did)
select oid, repo_did from seen_commits where repo_did is not null
on conflict do nothing;

alter table seen_commits drop column repo_did;

update repos
set activity_synced_at = null, activity_tips = '{}'
where deleted_at is null;
