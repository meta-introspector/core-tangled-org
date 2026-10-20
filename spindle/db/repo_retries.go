package db

import (
	"database/sql"
	"errors"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

func (d *DB) RepoRetryAttempts(repoDid syntax.DID) (int, error) {
	var attempts int
	err := d.QueryRow(`select attempts from repo_retries where repo_did = ?`, repoDid).Scan(&attempts)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, nil
	}
	return attempts, err
}

func (d *DB) PutRepoRetry(repoDid syntax.DID, attempts int, due time.Time) error {
	_, err := d.Exec(
		`insert into repo_retries (repo_did, attempts, due) values (?, ?, ?)
		 on conflict(repo_did) do update set attempts = excluded.attempts, due = excluded.due`,
		repoDid, attempts, due.Unix(),
	)
	return err
}

func (d *DB) DeleteRepoRetry(repoDid syntax.DID) error {
	_, err := d.Exec(`delete from repo_retries where repo_did = ?`, repoDid)
	return err
}

func (d *DB) DueRepoRetries(now time.Time) ([]syntax.DID, error) {
	return queryDIDs(d, `select repo_did from repo_retries where due <= ?`, now.Unix())
}
