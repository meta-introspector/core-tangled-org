package db

import (
	"database/sql"
	"errors"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

func (d *DB) DeclareRepo(repoDid, owner syntax.DID) error {
	_, err := d.Exec(
		`insert into declared_repos (repo_did, owner) values (?, ?)
		 on conflict(repo_did) do update set owner = excluded.owner`,
		repoDid.String(), owner.String(),
	)
	return err
}

func (d *DB) RepoDeclarer(repoDid syntax.DID) (syntax.DID, error) {
	var owner string
	err := d.QueryRow(`select owner from declared_repos where repo_did = ?`, repoDid.String()).Scan(&owner)
	if errors.Is(err, sql.ErrNoRows) {
		return "", nil
	}
	return syntax.DID(owner), err
}
