truncate seen_commits, commit_counts;

alter table seen_commits rename column committer to author;
alter table seen_commits rename column committed_at to authored_at;
alter index idx_seen_commits_committer rename to idx_seen_commits_author;

alter table commit_counts rename column committer to author;

update repos
set activity_synced_at = null, activity_tips = '{}'
where deleted_at is null;
