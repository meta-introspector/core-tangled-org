package db

import (
	"database/sql"
	"encoding/json"
	"fmt"
	"slices"
	"strings"
	"time"
)

// the raw token is never stored, only its hash
type ExecutorRegistration struct {
	Name             string
	CreatedAt        string
	ExpiresAt        *time.Time
	Labels           []string
	QuarantineReason *string
	QuarantinedAt    *string
}

func (d *DB) CreateExecutorToken(tokenHash string, expiresAt *time.Time) error {
	_, err := d.Exec(
		`insert into mill_executor_tokens (token_hash, expires_at) values (?, ?)`,
		tokenHash, expiryArg(expiresAt),
	)
	return err
}

func (d *DB) RegisterExecutor(name, tokenHash string, labels []string) error {
	normalized := normalizeLabels(labels)
	labelsBytes, err := json.Marshal(normalized)
	if err != nil {
		return err
	}

	tx, err := d.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()

	var expires sql.NullString
	err = tx.QueryRow(
		`select expires_at from mill_executor_tokens where token_hash = ?`,
		tokenHash,
	).Scan(&expires)
	if err == sql.ErrNoRows {
		return fmt.Errorf("unknown executor token")
	}
	if err != nil {
		return err
	}
	exp, hasExpiry, err := parseExpiry(expires)
	if err != nil {
		return err
	}
	if hasExpiry && time.Now().After(exp) {
		return fmt.Errorf("executor token expired at %s", exp.Format(time.RFC3339))
	}

	var registeredName string
	err = tx.QueryRow(
		`select name from mill_executors where token_hash = ?`,
		tokenHash,
	).Scan(&registeredName)
	if err != nil && err != sql.ErrNoRows {
		return err
	}
	if err == nil && registeredName != name {
		return fmt.Errorf("executor token is already registered to %q", registeredName)
	}

	res, err := tx.Exec(`
		insert into mill_executors (name, token_hash, labels)
		values (?, ?, ?)
		on conflict(name) do update set labels = excluded.labels
		where mill_executors.token_hash = excluded.token_hash
	`, name, tokenHash, string(labelsBytes))
	if err != nil {
		return err
	}
	changed, err := res.RowsAffected()
	if err != nil {
		return err
	}
	if changed == 0 {
		return fmt.Errorf("executor %q is already registered with another token", name)
	}
	return tx.Commit()
}

func (d *DB) ResolveExecutorToken(tokenHash string) (string, []string, bool, error) {
	var name string
	var expires sql.NullString
	var labelsRaw, quarantineReason sql.NullString
	err := d.QueryRow(`
		select e.name, t.expires_at, e.labels, e.quarantine_reason
		from mill_executors e
		join mill_executor_tokens t on t.token_hash = e.token_hash
		where e.token_hash = ?
	`, tokenHash).Scan(&name, &expires, &labelsRaw, &quarantineReason)
	if err == sql.ErrNoRows {
		return "", nil, false, nil
	}
	if err != nil {
		return "", nil, false, err
	}
	if quarantineReason.Valid {
		return "", nil, false, nil
	}
	exp, hasExpiry, err := parseExpiry(expires)
	if err != nil {
		return "", nil, false, err
	}
	if hasExpiry && time.Now().After(exp) {
		return "", nil, false, nil
	}
	var labels []string
	if labelsRaw.Valid && labelsRaw.String != "" {
		if err := json.Unmarshal([]byte(labelsRaw.String), &labels); err != nil {
			return "", nil, false, err
		}
	}
	return name, labels, true, nil
}

func (d *DB) QuarantineExecutor(name, reason string) error {
	_, err := d.Exec(
		`update mill_executors
		 set quarantine_reason = ?, quarantined_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
		 where name = ?`,
		reason, name,
	)
	return err
}

func (d *DB) ClearExecutorQuarantine(name string) (bool, error) {
	res, err := d.Exec(
		`update mill_executors set quarantine_reason = null, quarantined_at = null where name = ?`,
		name,
	)
	if err != nil {
		return false, err
	}
	n, err := res.RowsAffected()
	return n > 0, err
}

func (d *DB) RevokeExecutorToken(name string) (bool, error) {
	res, err := d.Exec(`
		delete from mill_executor_tokens
		where token_hash = (select token_hash from mill_executors where name = ?)
	`, name)
	if err != nil {
		return false, err
	}
	n, err := res.RowsAffected()
	return n > 0, err
}

func (d *DB) ListExecutorRegistrations() ([]ExecutorRegistration, error) {
	rows, err := d.Query(`
		select e.name, t.created_at, t.expires_at, e.labels,
		       e.quarantine_reason, e.quarantined_at
		from mill_executors e
		join mill_executor_tokens t on t.token_hash = e.token_hash
		order by e.name
	`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	var out []ExecutorRegistration
	for rows.Next() {
		var registration ExecutorRegistration
		var expires, labelsRaw, quarantineReason, quarantinedAt sql.NullString
		if err := rows.Scan(
			&registration.Name,
			&registration.CreatedAt,
			&expires,
			&labelsRaw,
			&quarantineReason,
			&quarantinedAt,
		); err != nil {
			return nil, err
		}
		exp, hasExpiry, err := parseExpiry(expires)
		if err != nil {
			return nil, err
		}
		if hasExpiry {
			registration.ExpiresAt = &exp
		}
		if labelsRaw.Valid && labelsRaw.String != "" {
			if err := json.Unmarshal([]byte(labelsRaw.String), &registration.Labels); err != nil {
				return nil, err
			}
		}
		if quarantineReason.Valid {
			registration.QuarantineReason = &quarantineReason.String
		}
		if quarantinedAt.Valid {
			registration.QuarantinedAt = &quarantinedAt.String
		}
		out = append(out, registration)
	}
	return out, rows.Err()
}

func normalizeLabels(labels []string) []string {
	var out []string
	seen := make(map[string]bool)
	for _, l := range labels {
		trimmed := strings.TrimSpace(l)
		if trimmed == "" {
			continue
		}
		if !seen[trimmed] {
			seen[trimmed] = true
			out = append(out, trimmed)
		}
	}
	slices.Sort(out)
	return out
}

func expiryArg(t *time.Time) any {
	if t == nil {
		return nil
	}
	return t.UTC().Format(time.RFC3339)
}

func parseExpiry(s sql.NullString) (time.Time, bool, error) {
	if !s.Valid {
		return time.Time{}, false, nil
	}
	t, err := time.Parse(time.RFC3339, s.String)
	if err != nil {
		return time.Time{}, false, err
	}
	return t, true, nil
}
