package db

import (
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

// the newest refresh of a repo that wrote anything. it lives apart from the repo row because a
// forget or a wipe deletes that row, and a stale register must still find what beat it
func (d *DB) AdvanceRepoTurn(repoDid syntax.DID, seq int64, now time.Time) (applied bool, err error) {
	res, err := d.Exec(
		`insert into repo_turns (repo_did, seq, touched) values (?, ?, ?)
		 on conflict(repo_did) do update set seq = excluded.seq, touched = excluded.touched
		 where excluded.seq >= repo_turns.seq`,
		repoDid.String(), seq, now.Unix(),
	)
	if err != nil {
		return false, err
	}
	n, err := res.RowsAffected()
	return n > 0, err
}

// a turn that old is long past the timeouts of the reads it made, so nothing can still be stale
// against it and an entry for a repo with no row has no reason to stay
func (d *DB) PruneRepoTurns(before time.Time) (int64, error) {
	res, err := d.Exec(
		`delete from repo_turns where touched < ?
		 and not exists (select 1 from repos where repos.repo_did = repo_turns.repo_did)`,
		before.Unix(),
	)
	if err != nil {
		return 0, err
	}
	return res.RowsAffected()
}
