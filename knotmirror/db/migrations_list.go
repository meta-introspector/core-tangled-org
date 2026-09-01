package db

import (
	"context"
	"database/sql"
	"fmt"

	"tangled.org/core/log"
)

var Migrations = []Migration{
	{
		Name: "repos_pk_to_repo_did",
		Fn:   reposPkToRepoDid,
	},
	{
		Name: "add_last_feed_to_hosts",
		Fn:   addLastFeedToHosts,
	},
	{
		Name: "git_commit_activity",
		Fn:   gitCommitActivity,
	},
}

func addLastFeedToHosts(ctx context.Context, tx *sql.Tx) error {
	return execAll(ctx, tx,
		`alter table hosts add column if not exists last_feed text not null default 'atproto'`,
	)
}

func reposPkToRepoDid(ctx context.Context, tx *sql.Tx) error {
	if _, err := tx.ExecContext(ctx,
		`alter table repos add column if not exists repo_did text`,
	); err != nil {
		return fmt.Errorf("adding repo_did column: %w", err)
	}
	var bad int
	if err := tx.QueryRowContext(ctx,
		`select count(*) from repos where repo_did is null or repo_did = ''`,
	).Scan(&bad); err != nil {
		return fmt.Errorf("counting rows with null repo_did: %w", err)
	}
	if bad > 0 {
		log.FromContext(ctx).Warn(
			"dropping repos with null repo_did; their on-disk dirs will be orphaned. re-crawl via tap to restore",
			"count", bad,
		)
		if _, err := tx.ExecContext(ctx,
			`delete from repos where repo_did is null or repo_did = ''`,
		); err != nil {
			return fmt.Errorf("deleting null repo_did rows: %w", err)
		}
	}
	return execAll(ctx, tx,
		`alter table repos alter column repo_did set not null`,
		`alter table repos drop constraint if exists repos_pkey`,
		`alter table repos add constraint repos_pkey primary key (repo_did)`,
	)
}

func execAll(ctx context.Context, tx *sql.Tx, stmts ...string) error {
	if len(stmts) == 0 {
		return nil
	}
	if _, err := tx.ExecContext(ctx, stmts[0]); err != nil {
		return err
	}
	return execAll(ctx, tx, stmts[1:]...)
}

func gitCommitActivity(ctx context.Context, tx *sql.Tx) error {
	return execAll(ctx, tx,
		`create table git_commit_jobs (
			repo_did text primary key references repos (repo_did) on delete cascade,
			state text not null default 'pending' check (state in ('pending', 'processing')),
			dirty boolean not null default false,
			retry_count integer not null default 0,
			retry_after timestamptz not null default now(),
			requested_at timestamptz not null default now(),
			claimed_at timestamptz,
			error_msg text not null default ''
		)`,
		`create index git_commit_jobs_pending
			on git_commit_jobs (retry_after, requested_at)
			where state = 'pending'`,
		`create table git_seen_commits (
			oid bytea primary key,
			committer text not null,
			committed_month date not null
		)`,
		`create index git_seen_commits_month
			on git_seen_commits (committed_month)`,
		`create table git_commit_counts (
			committer text not null,
			month date not null,
			commits bigint not null check (commits >= 0),
			updated_at timestamptz not null default now(),
			primary key (committer, month)
		)`,
		`create table git_commit_refs (
			repo_did text not null references repos (repo_did) on delete cascade,
			ref_name text not null,
			oid text not null,
			primary key (repo_did, ref_name)
		)`,
		`insert into git_commit_jobs (repo_did)
			select repo_did from repos
			on conflict (repo_did) do nothing`,
	)
}
