package db

import (
	"tangled.org/core/deliberi/models"
)

func AddInflightSignup(e Execer, signup models.InflightSignup) error {
	// strftime because migrated DBs keep constant '' column defaults
	query := `insert or replace into signups_inflight (email, invite_code, verification_token, expires_at, last_sent)
		values (?, ?, ?, strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '+24 hours'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))`
	_, err := e.Exec(query, signup.Email, signup.InviteCode, signup.VerificationToken)
	return err
}

func GetInflightByToken(e Execer, token string) (models.InflightSignup, error) {
	query := `select email, invite_code, verification_token, last_sent
		from signups_inflight
		where verification_token = ? and expires_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now')`
	var s models.InflightSignup
	err := e.QueryRow(query, token).Scan(&s.Email, &s.InviteCode, &s.VerificationToken, &s.LastSent)
	return s, err
}

// GetInflightByEmail returns the live (unexpired) row; sql.ErrNoRows when none.
func GetInflightByEmail(e Execer, email string) (models.InflightSignup, error) {
	query := `select email, invite_code, verification_token, last_sent
		from signups_inflight
		where email = ? and expires_at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now')`
	var s models.InflightSignup
	err := e.QueryRow(query, email).Scan(&s.Email, &s.InviteCode, &s.VerificationToken, &s.LastSent)
	return s, err
}

func UpdateInflightLastSent(e Execer, email string) error {
	_, err := e.Exec(`update signups_inflight set last_sent = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') where email = ?`, email)
	return err
}

// DeleteExpiredInflightSignups frees the PDS invite codes of stale signups;
// handlers call it on a lookup miss.
func DeleteExpiredInflightSignups(e Execer) error {
	_, err := e.Exec(`delete from signups_inflight
		where expires_at <> '' and expires_at <= strftime('%Y-%m-%dT%H:%M:%SZ', 'now')`)
	return err
}

func DeleteInflightSignup(e Execer, email string) error {
	query := `delete from signups_inflight where email = ?`
	_, err := e.Exec(query, email)
	return err
}
