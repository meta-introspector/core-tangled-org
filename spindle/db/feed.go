package db

import (
	"database/sql"
	"errors"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

func (d *DB) LoadFeedCursor(knot string) (int64, error) {
	var seq int64
	err := d.QueryRow(`select seq from feed_cursors where knot = ?`, knot).Scan(&seq)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, nil
	}
	return seq, err
}

func (d *DB) StoreFeedCursor(knot string, seq int64) error {
	_, err := d.Exec(
		`insert into feed_cursors (knot, seq) values (?, ?)
		 on conflict(knot) do update set seq = excluded.seq`,
		knot, seq,
	)
	return err
}

func (d *DB) FeedRefSha(repoDid syntax.DID, rkey string) (string, bool, error) {
	var sha string
	err := d.QueryRow(
		`select sha from feed_refs where repo_did = ? and rkey = ?`,
		repoDid.String(), rkey,
	).Scan(&sha)
	if errors.Is(err, sql.ErrNoRows) {
		return "", false, nil
	}
	if err != nil {
		return "", false, err
	}
	return sha, true, nil
}

func (d *DB) PutFeedRef(repoDid syntax.DID, rkey, sha string) error {
	_, err := d.Exec(
		`insert into feed_refs (repo_did, rkey, sha) values (?, ?, ?)
		 on conflict(repo_did, rkey) do update set sha = excluded.sha`,
		repoDid.String(), rkey, sha,
	)
	return err
}

func (d *DB) SeedFeedRef(repoDid syntax.DID, rkey, sha string) error {
	_, err := d.Exec(
		`insert into feed_refs (repo_did, rkey, sha) values (?, ?, ?)
		 on conflict(repo_did, rkey) do nothing`,
		repoDid.String(), rkey, sha,
	)
	return err
}

func (d *DB) DeleteFeedRef(repoDid syntax.DID, rkey string) error {
	_, err := d.Exec(
		`delete from feed_refs where repo_did = ? and rkey = ?`,
		repoDid.String(), rkey,
	)
	return err
}

func (d *DB) DeleteFeedRefsByRepoDid(repoDid syntax.DID) error {
	_, err := d.Exec(`delete from feed_refs where repo_did = ?`, repoDid.String())
	return err
}
