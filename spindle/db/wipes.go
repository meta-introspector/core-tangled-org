package db

import (
	"database/sql"
	"strings"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

type Wipe struct {
	RepoDid  syntax.DID
	Reason   string
	Steps    []string
	Attempts int
	Due      time.Time
}

// one tx, or a repo could lose its rows with no wipe row to finish it
// an existing wipe starts over, the repo may have come back since
func (d *DB) ClaimWipe(repoDid syntax.DID, reason string, steps []string, due time.Time) error {
	tx, err := d.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if _, err := tx.Exec(
		`insert into wipes (repo_did, reason, steps, attempts, due) values (?, ?, ?, 0, ?)
		 on conflict(repo_did) do update set reason = excluded.reason, steps = excluded.steps, attempts = 0, due = excluded.due`,
		repoDid.String(), reason, strings.Join(steps, ","), due.Unix(),
	); err != nil {
		return err
	}
	if _, err := tx.Exec(`delete from repo_pushes where repo_did = ?`, repoDid.String()); err != nil {
		return err
	}
	if _, err := tx.Exec(`delete from declared_repos where repo_did = ?`, repoDid.String()); err != nil {
		return err
	}
	if _, err := tx.Exec(`delete from repos where repo_did = ?`, repoDid.String()); err != nil {
		return err
	}
	return tx.Commit()
}

// no wipe row is sql.ErrNoRows, not nil
func (d *DB) GetWipe(repoDid syntax.DID) (*Wipe, error) {
	w := Wipe{RepoDid: repoDid}
	var steps string
	var due int64
	if err := d.QueryRow(
		`select reason, steps, attempts, due from wipes where repo_did = ?`, repoDid.String(),
	).Scan(&w.Reason, &steps, &w.Attempts, &due); err != nil {
		return nil, err
	}
	if steps != "" {
		w.Steps = strings.Split(steps, ",")
	}
	w.Due = time.Unix(due, 0)
	return &w, nil
}

func (d *DB) WipeExists(repoDid syntax.DID) (bool, error) {
	var one int
	err := d.QueryRow(`select 1 from wipes where repo_did = ?`, repoDid.String()).Scan(&one)
	if err == sql.ErrNoRows {
		return false, nil
	}
	return err == nil, err
}

func (d *DB) FinishWipeStep(repoDid syntax.DID, step string) error {
	tx, err := d.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	var steps string
	if err := tx.QueryRow(`select steps from wipes where repo_did = ?`, repoDid.String()).Scan(&steps); err != nil {
		if err == sql.ErrNoRows {
			return nil
		}
		return err
	}
	var left []string
	for _, s := range strings.Split(steps, ",") {
		if s != step && s != "" {
			left = append(left, s)
		}
	}
	if len(left) == 0 {
		_, err = tx.Exec(`delete from wipes where repo_did = ?`, repoDid.String())
	} else {
		_, err = tx.Exec(`update wipes set steps = ? where repo_did = ?`, strings.Join(left, ","), repoDid.String())
	}
	if err != nil {
		return err
	}
	return tx.Commit()
}

func (d *DB) FailWipe(repoDid syntax.DID, attempts int, due time.Time) error {
	_, err := d.Exec(`update wipes set attempts = ?, due = ? where repo_did = ?`, attempts, due.Unix(), repoDid.String())
	return err
}

func (d *DB) DueWipes(now time.Time) ([]syntax.DID, error) {
	return queryDIDs(d, `select repo_did from wipes where due <= ?`, now.Unix())
}
