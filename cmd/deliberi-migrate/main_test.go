package main

import (
	"context"
	"database/sql"
	"path/filepath"
	"testing"

	appviewdb "tangled.org/core/appview/db"
	deldb "tangled.org/core/deliberi/db"
	"tangled.org/core/sqlite"
)

func TestCopyNewsletterPreferences(t *testing.T) {
	ctx := context.Background()
	dir := t.TempDir()

	src, err := appviewdb.Make(ctx, filepath.Join(dir, "appview.db"))
	if err != nil {
		t.Fatalf("appview db: %v", err)
	}
	defer src.Close()
	if err := appviewdb.UpsertNewsletterPref(src, "did:plc:alice", appviewdb.NewsletterStatusSubscribed, "Alice@Example.com"); err != nil {
		t.Fatal(err)
	}
	if err := appviewdb.UpsertNewsletterPref(src, "did:plc:bob", appviewdb.NewsletterStatusDismissed, ""); err != nil {
		t.Fatal(err)
	}
	if _, err := src.Exec(`update newsletter_preferences set updated_at = '2026-05-01T10:00:00Z' where user_did = 'did:plc:alice'`); err != nil {
		t.Fatal(err)
	}

	dstPath := filepath.Join(dir, "deliberi.db")
	dst, err := sqlite.Open(dstPath)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := dst.Exec(deliberiSchema); err != nil {
		t.Fatalf("schema: %v", err)
	}
	tx, err := dst.Begin()
	if err != nil {
		t.Fatal(err)
	}
	if err := copyNewsletterPreferences(src.DB, tx); err != nil {
		t.Fatalf("copy: %v", err)
	}
	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}
	dst.Close()

	// the migrated file has to open as a live deliberi database
	migrated, err := deldb.Make(ctx, dstPath)
	if err != nil {
		t.Fatalf("deliberi db: %v", err)
	}
	defer migrated.Close()

	type row struct {
		status    string
		email     sql.NullString
		updatedAt string
	}
	get := func(did string) row {
		t.Helper()
		var r row
		if err := migrated.QueryRow(`select status, email, updated_at from newsletter_preferences where user_did = ?`, did).Scan(&r.status, &r.email, &r.updatedAt); err != nil {
			t.Fatalf("%s: %v", did, err)
		}
		return r
	}

	if got := get("did:plc:alice"); got.status != "subscribed" || got.email.String != "Alice@Example.com" || got.updatedAt != "2026-05-01T10:00:00Z" {
		t.Errorf("alice = %+v, want subscribed, Alice@Example.com, 2026-05-01T10:00:00Z", got)
	}
	if got := get("did:plc:bob"); got.status != "dismissed" || got.email.Valid {
		t.Errorf("bob = %+v, want dismissed with null email", got)
	}

	if err := deldb.UpsertNewsletterPref(migrated, "did:plc:alice", deldb.NewsletterStatusDismissed, ""); err != nil {
		t.Fatalf("upsert on migrated row: %v", err)
	}
	if got := get("did:plc:alice"); got.status != "dismissed" || got.email.String != "Alice@Example.com" {
		t.Errorf("alice after dismiss = %+v, want dismissed keeping Alice@Example.com", got)
	}
}

// open dst the way main does, with the source attached
func migrateWith(t *testing.T, src *appviewdb.DB, dir string, steps ...func(*sql.Tx) error) *deldb.DB {
	t.Helper()
	ctx := context.Background()
	dstPath := filepath.Join(dir, "deliberi.db")
	dst, err := sqlite.Open(dstPath)
	if err != nil {
		t.Fatal(err)
	}
	conn, err := dst.Conn(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := conn.ExecContext(ctx, deliberiSchema); err != nil {
		t.Fatalf("schema: %v", err)
	}
	if _, err := conn.ExecContext(ctx, "attach database ? as appview", filepath.Join(dir, "appview.db")); err != nil {
		t.Fatal(err)
	}
	tx, err := conn.BeginTx(ctx, nil)
	if err != nil {
		t.Fatal(err)
	}
	for _, step := range steps {
		if err := step(tx); err != nil {
			t.Fatal(err)
		}
	}
	if err := tx.Commit(); err != nil {
		t.Fatal(err)
	}
	conn.Close()
	dst.Close()

	migrated, err := deldb.Make(ctx, dstPath)
	if err != nil {
		t.Fatalf("deliberi db: %v", err)
	}
	t.Cleanup(func() { migrated.Close() })
	return migrated
}

func TestCopyNotificationPreferencesKeepsEveryOptOut(t *testing.T) {
	dir := t.TempDir()
	src, err := appviewdb.Make(context.Background(), filepath.Join(dir, "appview.db"))
	if err != nil {
		t.Fatalf("appview db: %v", err)
	}
	defer src.Close()
	if _, err := src.Exec(`insert into notification_preferences (user_did, pull_merged, issue_closed, user_mentioned, email_notifications) values ('did:plc:alice', 0, 0, 0, 1)`); err != nil {
		t.Fatal(err)
	}

	migrated := migrateWith(t, src, dir, func(tx *sql.Tx) error { return copyNotificationPreferences(src.DB, tx) })

	var merged, closed, mentioned, email bool
	if err := migrated.QueryRow(`select pull_merged, issue_closed, user_mentioned, email_notifications from notification_preferences where user_did = 'did:plc:alice'`).
		Scan(&merged, &closed, &mentioned, &email); err != nil {
		t.Fatal(err)
	}
	if merged || closed || mentioned || !email {
		t.Errorf("pull_merged=%v issue_closed=%v user_mentioned=%v email_notifications=%v, want false false false true", merged, closed, mentioned, email)
	}
}

func TestMigrateRepoNamesSkipsReposWithoutARepoDid(t *testing.T) {
	dir := t.TempDir()
	src, err := appviewdb.Make(context.Background(), filepath.Join(dir, "appview.db"))
	if err != nil {
		t.Fatalf("appview db: %v", err)
	}
	defer src.Close()
	if _, err := src.Exec(`
		insert into repos (did, name, knot, rkey, at_uri, repo_did) values
			('did:plc:alice', 'kept', 'knot', 'a', 'at://did:plc:alice/sh.tangled.repo/a', 'did:plc:repo1'),
			('did:plc:alice', 'old-a', 'knot', 'b', 'at://did:plc:alice/sh.tangled.repo/b', null),
			('did:plc:alice', 'old-b', 'knot', 'c', 'at://did:plc:alice/sh.tangled.repo/c', null)`); err != nil {
		t.Fatal(err)
	}

	migrated := migrateWith(t, src, dir, migrateRepoNames)

	var rows int
	if err := migrated.QueryRow(`select count(*) from repo_names`).Scan(&rows); err != nil {
		t.Fatal(err)
	}
	if rows != 1 {
		t.Errorf("repo_names has %d rows, want only the repo with a repo_did", rows)
	}
}
