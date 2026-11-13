package db

import (
	"database/sql"
	"errors"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

// outlives the repo's rows, only a public manifest clears it
func (d *DB) SetRepoPrivate(repoDid syntax.DID, private bool) error {
	if private {
		_, err := d.Exec(`insert or ignore into private_repos (repo_did) values (?)`, repoDid.String())
		return err
	}
	_, err := d.Exec(`delete from private_repos where repo_did = ?`, repoDid.String())
	return err
}

func (d *DB) IsRepoPrivate(repoDid syntax.DID) (bool, error) {
	var one int
	err := d.QueryRow(`select 1 from private_repos where repo_did = ?`, repoDid.String()).Scan(&one)
	if errors.Is(err, sql.ErrNoRows) {
		return false, nil
	}
	return err == nil, err
}
