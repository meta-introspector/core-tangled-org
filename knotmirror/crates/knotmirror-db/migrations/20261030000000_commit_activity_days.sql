truncate seen_commits, commit_counts;

alter table seen_commits rename column month to day;
alter index idx_seen_commits_month rename to idx_seen_commits_day;
alter table commit_counts rename column month to day;

update repos
set activity_synced_at      = null,
    activity_tips           = '{}',
    activity_error          = null,
    activity_retry_count    = 0,
    activity_retry_after_us = null;
