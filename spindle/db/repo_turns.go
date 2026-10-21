package db

import (
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

// kept out of the repo row, a forget or wipe deletes that and a stale register must still lose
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

func (d *DB) NewestRepoTurn() (int64, error) {
	var seq int64
	err := d.QueryRow(`select coalesce(max(seq), 0) from repo_turns`).Scan(&seq)
	return seq, err
}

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
