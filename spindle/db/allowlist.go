package db

import (
	"database/sql"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

func AddToAllowlist(q DBTX, did syntax.DID) error {
	_, err := q.Exec(`insert or ignore into instance_allowlist (did) values (?)`, did)
	return err
}

func RemoveFromAllowlist(q DBTX, did syntax.DID) error {
	_, err := q.Exec(`delete from instance_allowlist where did = ?`, did)
	return err
}

func AllowlistContains(q DBTX, did syntax.DID) (bool, error) {
	var one int
	err := q.QueryRow(`select 1 from instance_allowlist where did = ?`, did).Scan(&one)
	switch {
	case err == sql.ErrNoRows:
		return false, nil
	case err != nil:
		return false, err
	default:
		return true, nil
	}
}

func ListAllowlist(q DBTX) ([]syntax.DID, error) {
	rows, err := q.Query(`select did from instance_allowlist order by did asc`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	dids := []syntax.DID{}
	for rows.Next() {
		var did string
		if err := rows.Scan(&did); err != nil {
			return nil, err
		}
		parsed, err := syntax.ParseDID(did)
		if err != nil {
			continue
		}
		dids = append(dids, parsed)
	}
	return dids, rows.Err()
}

func Enrolls(q DBTX, did syntax.DID) (bool, error) {
	var banned, listed bool
	var count int64
	err := q.QueryRow(`
		select
			exists(select 1 from bans where subject_did = ?),
			(select count(*) from instance_allowlist),
			exists(select 1 from instance_allowlist where did = ?)`,
		did, did,
	).Scan(&banned, &count, &listed)
	if err != nil {
		return false, err
	}
	return !banned && (count == 0 || listed), nil
}

