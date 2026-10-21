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

func (d *DB) CountRepoRetries() (int, error) {
	var n int
	err := d.QueryRow(`select count(*) from repo_retries`).Scan(&n)
	return n, err
}

func (d *DB) DueRepoRetries(now time.Time) ([]syntax.DID, error) {
	return queryDIDs(d, `select repo_did from repo_retries where due <= ?`, now.Unix())
}

// a live pull request record whose handler failed before it changed anything
type RecordRetry struct {
	RepoDid    syntax.DID
	Collection string
	Rkey       string
}

func (d *DB) RecordRetryAttempts(r RecordRetry) (int, error) {
	var attempts int
	err := d.QueryRow(
		`select attempts from record_retries where repo_did = ? and collection = ? and rkey = ?`,
		r.RepoDid, r.Collection, r.Rkey,
	).Scan(&attempts)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, nil
	}
	return attempts, err
}

func (d *DB) PutRecordRetry(r RecordRetry, attempts int, due time.Time) error {
	_, err := d.Exec(
		`insert into record_retries (repo_did, collection, rkey, attempts, due) values (?, ?, ?, ?, ?)
		 on conflict(repo_did, collection, rkey) do update set attempts = excluded.attempts, due = excluded.due`,
		r.RepoDid, r.Collection, r.Rkey, attempts, due.Unix(),
	)
	return err
}

func (d *DB) DeleteRecordRetry(r RecordRetry) error {
	_, err := d.Exec(
		`delete from record_retries where repo_did = ? and collection = ? and rkey = ?`,
		r.RepoDid, r.Collection, r.Rkey,
	)
	return err
}

func (d *DB) DueRecordRetries(now time.Time) ([]RecordRetry, error) {
	rows, err := d.Query(`select repo_did, collection, rkey from record_retries where due <= ?`, now.Unix())
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []RecordRetry
	for rows.Next() {
		var r RecordRetry
		var did string
		if err := rows.Scan(&did, &r.Collection, &r.Rkey); err != nil {
			return nil, err
		}
		r.RepoDid = syntax.DID(did)
		out = append(out, r)
	}
	return out, rows.Err()
}
