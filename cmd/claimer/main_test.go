package main

import (
	"database/sql"
	"strings"
	"testing"

	_ "github.com/mattn/go-sqlite3"
)

func TestClaimSQLFreesExpiredDomainBeforeRename(t *testing.T) {
	var b strings.Builder
	writeClaimSQL(&b, "did:plc:y", "bob.tngl.sh")
	statements := strings.Split(strings.TrimSuffix(b.String(), ";\n"), ";\n")
	if len(statements) != 3 {
		t.Fatalf("claim operations = %d, want undelete, delete, rename", len(statements))
	}
	setup := func() *sql.DB {
		t.Helper()
		db, err := sql.Open("sqlite3", ":memory:")
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { db.Close() })
		_, err = db.Exec(`CREATE TABLE domain_claims (
			did TEXT NOT NULL UNIQUE,
			domain TEXT NOT NULL UNIQUE,
			deleted TEXT
		);
		INSERT INTO domain_claims (did, domain, deleted) VALUES
			('did:plc:z', 'bob.tngl.sh', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-40 days')),
			('did:plc:y', 'bob.tngl.io', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-40 days'));`)
		if err != nil {
			t.Fatal(err)
		}
		return db
	}
	oldOrder := strings.Join([]string{statements[0], statements[2], statements[1]}, ";\n") + ";"
	if _, err := setup().Exec(oldOrder); err == nil || !strings.Contains(err.Error(), "UNIQUE constraint failed") {
		t.Fatalf("old rename-before-delete error = %v, want UNIQUE violation", err)
	}
	db := setup()
	if _, err := db.Exec(b.String()); err != nil {
		t.Fatalf("claim SQL after freeing the domain: %v", err)
	}
	var owner string
	if err := db.QueryRow("SELECT did FROM domain_claims WHERE domain = 'bob.tngl.sh' AND deleted IS NULL").Scan(&owner); err != nil {
		t.Fatal(err)
	}
	if owner != "did:plc:y" {
		t.Fatalf("domain owner = %q, want did:plc:y", owner)
	}
}
