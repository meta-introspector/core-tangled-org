package db

import (
	"context"
	"database/sql"
	"path/filepath"
	"strings"
	"testing"

	"tangled.org/core/deliberi/models"
)

func TestMakeUpgradesLegacySignupsInflight(t *testing.T) {
	path := filepath.Join(t.TempDir(), "legacy.db")

	legacy, err := sql.Open("sqlite3", path)
	if err != nil {
		t.Fatalf("sql.Open: %v", err)
	}
	if _, err := legacy.Exec(`create table signups_inflight (
		id integer primary key autoincrement,
		email text not null unique,
		invite_code text not null,
		created text not null default (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
	)`); err != nil {
		t.Fatalf("create legacy table: %v", err)
	}
	if _, err := legacy.Exec(`insert into signups_inflight (email, invite_code) values
		('a@example.com', 'code-a'),
		('b@example.com', 'code-b')`); err != nil {
		t.Fatalf("seed legacy rows: %v", err)
	}
	if err := legacy.Close(); err != nil {
		t.Fatalf("close legacy db: %v", err)
	}

	d, err := Make(context.Background(), path)
	if err != nil {
		t.Fatalf("Make on legacy db: %v", err)
	}
	defer d.Close()

	rows, err := d.Query(`select email, verification_token, expires_at, last_sent from signups_inflight order by email`)
	if err != nil {
		t.Fatalf("query upgraded rows: %v", err)
	}
	defer rows.Close()

	type row struct {
		email, token, expires, lastSent string
	}
	var got []row
	for rows.Next() {
		var r row
		if err := rows.Scan(&r.email, &r.token, &r.expires, &r.lastSent); err != nil {
			t.Fatalf("scan: %v", err)
		}
		got = append(got, r)
	}
	if err := rows.Err(); err != nil {
		t.Fatalf("rows: %v", err)
	}
	if len(got) != 2 {
		t.Fatalf("row count = %d, want 2", len(got))
	}
	tokens := map[string]bool{}
	for _, r := range got {
		if len(r.token) != 64 {
			t.Errorf("token %q for %s not 64 chars", r.token, r.email)
		}
		if r.expires == "" {
			t.Errorf("expires_at empty for %s", r.email)
		}
		if r.lastSent == "" {
			t.Errorf("last_sent empty for %s", r.email)
		}
		if tokens[r.token] {
			t.Errorf("duplicate token %q", r.token)
		}
		tokens[r.token] = true
	}

	var indexName string
	err = d.QueryRow(`select name from sqlite_master
		where type = 'index' and name = 'signups_inflight_verification_token_unique'`).Scan(&indexName)
	if err != nil {
		t.Fatalf("unique index missing after upgrade: %v", err)
	}
	if !strings.Contains(indexName, "verification_token_unique") {
		t.Fatalf("unexpected index name %q", indexName)
	}
}

func TestMakeFreshSignupsInflight(t *testing.T) {
	d, err := Make(context.Background(), filepath.Join(t.TempDir(), "fresh.db"))
	if err != nil {
		t.Fatalf("Make: %v", err)
	}
	defer d.Close()

	if err := AddInflightSignup(d, models.InflightSignup{Email: "c@example.com", InviteCode: "code-c", VerificationToken: strings.Repeat("ab", 32)}); err != nil {
		t.Fatalf("AddInflightSignup: %v", err)
	}
	row, err := GetInflightByEmail(d, "c@example.com")
	if err != nil {
		t.Fatalf("GetInflightByEmail: %v", err)
	}
	if row.LastSent == "" {
		t.Errorf("last_sent not set on insert")
	}
}
