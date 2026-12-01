package db

import (
	"context"
	"database/sql"
	"errors"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

// outlives the repo's rows, only a public manifest clears it
func (d *DB) SetRepoPrivate(repoDid syntax.DID, private bool) error {
	if private {
		tx, err := d.Begin()
		if err != nil {
			return err
		}
		defer tx.Rollback()
		if _, err := tx.Exec(`insert or ignore into private_repos (repo_did) values (?)`, repoDid); err != nil {
			return err
		}
		result, err := tx.Exec(`insert or ignore into ever_private_repos (repo_did) values (?)`, repoDid)
		if err != nil {
			return err
		}
		changed, err := result.RowsAffected()
		if err != nil {
			return err
		}
		if changed > 0 {
			if _, err := tx.Exec(`update pipelines set private_run = 1 where repo_did = ?`, repoDid); err != nil {
				return err
			}
		}
		if _, err := tx.Exec(`update repos set confirmed_public = 0 where repo_did = ?`, repoDid); err != nil {
			return err
		}
		return tx.Commit()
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

// no private marker only means public for a repo we know
func (d *DB) RepoPrivacy(ctx context.Context, did syntax.DID) (*bool, error) {
	if d == nil || did == "" {
		return nil, nil
	}
	var private, known bool
	err := d.QueryRowContext(ctx, `
  select exists (select 1 from private_repos where repo_did = ?1),
         exists (select 1 from repos where repo_did = ?1)
 `, did.String()).Scan(&private, &known)
	if err != nil {
		return nil, err
	}
	if !private && !known {
		return nil, nil
	}
	return &private, nil
}

func (d *DB) WasPrivate(ctx context.Context, did syntax.DID) (bool, error) {
	var private bool
	err := d.QueryRowContext(ctx, `select exists (select 1 from ever_private_repos where repo_did = ?)`, did).Scan(&private)
	return private, err
}
