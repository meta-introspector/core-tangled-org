package db

import (
	"database/sql"
	"errors"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

func (d *DB) RepoRetryAttempts(repoDid syntax.DID) (int, error) {
	attempts, _, err := d.RepoRetryRow(repoDid)
	return attempts, err
}

func (d *DB) RepoRetryRow(repoDid syntax.DID) (attempts int, exists bool, err error) {
	err = d.QueryRow(`select attempts from repo_retries where repo_did = ?`, repoDid).Scan(&attempts)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, false, nil
	}
	return attempts, err == nil, err
}

func (d *DB) RepoRetryDue(repoDid syntax.DID, now time.Time) (marked, due bool, err error) {
	var at int64
	err = d.QueryRow(`select due from repo_retries where repo_did = ?`, repoDid).Scan(&at)
	if errors.Is(err, sql.ErrNoRows) {
		return false, false, nil
	}
	return err == nil, at <= now.Unix(), err
}

func (d *DB) RepoRetryEpoch(repoDid syntax.DID) (int64, error) {
	var epoch int64
	err := d.QueryRow(`select epoch from repo_retries where repo_did = ?`, repoDid).Scan(&epoch)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, nil
	}
	return epoch, err
}

// a failed repo's due can only move earlier, to now plus this, and spam can't stall it
const failedMarkDelay = 5 * time.Second

// every mark bumps the epoch, and a job that read the old one can't clear it
func (d *DB) MarkRepoDirty(repoDid syntax.DID, now time.Time, known bool, capacity int) (bool, error) {
	tx, err := d.Begin()
	if err != nil {
		return false, err
	}
	defer tx.Rollback()
	if !known {
		// only failed rows get evicted, otherwise a knot could push out real repos with made up dids
		if _, err := tx.Exec(
			`delete from repo_retries
			 where rowid = (select rowid from repo_retries where attempts > 0 order by epoch limit 1)
			   and (select count(*) from repo_retries) >= ?
			   and not exists (select 1 from repo_retries where repo_did = ?)`,
			capacity, repoDid,
		); err != nil {
			return false, err
		}
	}
	res, err := tx.Exec(
		`insert into repo_retries (repo_did, attempts, due, epoch)
		 select ?, 0, ?, ?
		 where ? or (select count(*) from repo_retries) < ? or exists (select 1 from repo_retries where repo_did = ?)
		 on conflict(repo_did) do update set epoch = max(epoch + 1, excluded.epoch), due = min(due, excluded.due + case when attempts > 0 then ? else 0 end)`,
		repoDid, now.Unix(), now.UnixNano(), known, capacity, repoDid, int64(failedMarkDelay/time.Second),
	)
	if err != nil {
		return false, err
	}
	n, err := res.RowsAffected()
	if err != nil {
		return false, err
	}
	return n > 0, tx.Commit()
}

func (d *DB) ClearRepoRetryAt(repoDid syntax.DID, epoch int64) error {
	_, err := d.Exec(`delete from repo_retries where repo_did = ? and epoch = ?`, repoDid, epoch)
	return err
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

type RecordMark struct {
	RecordRetry
	Epoch int64
}

func (d *DB) RecordRetryEpoch(r RecordRetry) (int64, error) {
	var epoch int64
	err := d.QueryRow(
		`select epoch from record_retries where repo_did = ? and collection = ? and rkey = ?`,
		r.RepoDid, r.Collection, r.Rkey,
	).Scan(&epoch)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, nil
	}
	return epoch, err
}

func (d *DB) MarkRecordDirty(r RecordRetry, now time.Time, perRepo int) error {
	tx, err := d.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if _, err := tx.Exec(
		`delete from record_retries
		 where repo_did = ? and rowid in (
		   select rowid from record_retries where repo_did = ?
		   order by epoch limit max(0, (select count(*) from record_retries where repo_did = ?) - ? + 1))
		   and not exists (select 1 from record_retries where repo_did = ? and collection = ? and rkey = ?)`,
		r.RepoDid, r.RepoDid, r.RepoDid, perRepo, r.RepoDid, r.Collection, r.Rkey,
	); err != nil {
		return err
	}
	if _, err := tx.Exec(
		`insert into record_retries (repo_did, collection, rkey, attempts, due, epoch)
		 values (?, ?, ?, 0, ?, ?)
		 on conflict(repo_did, collection, rkey) do update set epoch = max(epoch + 1, excluded.epoch), due = min(due, excluded.due + case when attempts > 0 then ? else 0 end)`,
		r.RepoDid, r.Collection, r.Rkey, now.Unix(), now.UnixNano(), int64(failedMarkDelay/time.Second),
	); err != nil {
		return err
	}
	return tx.Commit()
}

func (d *DB) ClearRecordRetryAt(r RecordRetry, epoch int64) error {
	_, err := d.Exec(
		`delete from record_retries where repo_did = ? and collection = ? and rkey = ? and epoch = ?`,
		r.RepoDid, r.Collection, r.Rkey, epoch,
	)
	return err
}

func (d *DB) DueRecordMarksOf(repoDid syntax.DID, now time.Time) ([]RecordMark, error) {
	rows, err := d.Query(
		`select collection, rkey, epoch from record_retries where repo_did = ? and due <= ? order by collection, rkey`,
		repoDid, now.Unix(),
	)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []RecordMark
	for rows.Next() {
		m := RecordMark{RecordRetry: RecordRetry{RepoDid: repoDid}}
		if err := rows.Scan(&m.Collection, &m.Rkey, &m.Epoch); err != nil {
			return nil, err
		}
		out = append(out, m)
	}
	return out, rows.Err()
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

// a repo in repo_retries already gets retried whole, skip it here
func (d *DB) DueRecordMarkRepos(now time.Time) ([]syntax.DID, error) {
	return queryDIDs(d,
		`select distinct repo_did from record_retries
		 where due <= ? and repo_did not in (select repo_did from repo_retries)`,
		now.Unix(),
	)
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
