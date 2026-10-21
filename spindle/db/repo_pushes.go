package db

import (
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

func (d *DB) RecordPush(repoDid syntax.DID, ref, oldSha, newSha string, now time.Time) (first bool, err error) {
	res, err := d.Exec(
		`insert or ignore into repo_pushes (repo_did, ref, old_sha, new_sha, seen) values (?, ?, ?, ?, ?)`,
		repoDid.String(), ref, oldSha, newSha, now.Unix(),
	)
	if err != nil {
		return false, err
	}
	n, err := res.RowsAffected()
	return n > 0, err
}

// older rows can go once the knot stops resending past its outbox max age
func (d *DB) PruneRepoPushes(before time.Time) (int64, error) {
	res, err := d.Exec(`delete from repo_pushes where seen < ?`, before.Unix())
	if err != nil {
		return 0, err
	}
	return res.RowsAffected()
}
