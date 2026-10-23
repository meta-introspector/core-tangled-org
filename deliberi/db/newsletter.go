package db

import (
	"database/sql"
	"errors"
	"fmt"
)

// both hide the signup prompt; kept apart so dismissed-but-unsubscribed users
// can be re-prompted or reconciled with resend later
const (
	NewsletterStatusSubscribed = "subscribed"
	NewsletterStatusDismissed  = "dismissed"
)

// an empty email keeps whatever address the row already holds
func UpsertNewsletterPref(e Execer, did, status, email string) error {
	if status != NewsletterStatusSubscribed && status != NewsletterStatusDismissed {
		return fmt.Errorf("invalid newsletter status %q", status)
	}

	var emailArg any
	if email != "" {
		emailArg = email
	}

	_, err := e.Exec(
		`insert into newsletter_preferences (user_did, status, email, updated_at)
		 values (?, ?, ?, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
		 on conflict(user_did) do update set
		     status = excluded.status,
		     email = coalesce(excluded.email, newsletter_preferences.email),
		     updated_at = excluded.updated_at`,
		did,
		status,
		emailArg,
	)
	if err != nil {
		return fmt.Errorf("upsert newsletter pref: %w", err)
	}
	return nil
}

// "" when the account has no row
func GetNewsletterStatus(e Execer, did string) (string, error) {
	var status string
	err := e.QueryRow(`select status from newsletter_preferences where user_did = ?`, did).Scan(&status)
	if errors.Is(err, sql.ErrNoRows) {
		return "", nil
	}
	return status, err
}
