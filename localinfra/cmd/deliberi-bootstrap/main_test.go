package main

import (
	"context"
	"os"
	"strings"
	"testing"

	deldb "tangled.org/core/deliberi/db"
)

func TestParseVerifiedEmailFixtures(t *testing.T) {
	fixtures, err := parseVerifiedEmailFixtures(strings.NewReader(`
{"did":"did:plc:alicefixture","email":" ALICE@Example.Test "}
{"did":"did:plc:bobfixture","email":"bob@example.test"}
`))
	if err != nil {
		t.Fatal(err)
	}
	if len(fixtures) != 2 {
		t.Fatalf("len(fixtures) = %d, want 2", len(fixtures))
	}
	if got, want := fixtures[0].Email, "alice@example.test"; got != want {
		t.Fatalf("email = %q, want %q", got, want)
	}
}

func TestParseVerifiedEmailFixturesRejectsConflictingOwners(t *testing.T) {
	_, err := parseVerifiedEmailFixtures(strings.NewReader(`
{"did":"did:plc:alicefixture","email":"shared@example.test"}
{"did":"did:plc:bobfixture","email":"shared@example.test"}
`))
	if err == nil || !strings.Contains(err.Error(), "assigns shared@example.test to both") {
		t.Fatalf("error = %v, want conflicting owner error", err)
	}
}

func TestBootstrapVerifiedEmailsIsIdempotent(t *testing.T) {
	ctx := context.Background()
	dbPath := t.TempDir() + "/deliberi.db"
	fixturePath := t.TempDir() + "/verified-emails.jsonl"
	fixture := `{"did":"did:plc:alicefixture","email":"alice@example.test"}
{"did":"did:plc:bobfixture","email":"bob@example.test"}
`
	if err := writeFixture(fixturePath, fixture); err != nil {
		t.Fatal(err)
	}

	for range 2 {
		if err := bootstrapVerifiedEmails(ctx, dbPath, fixturePath); err != nil {
			t.Fatal(err)
		}
	}

	database, err := deldb.Make(ctx, dbPath)
	if err != nil {
		t.Fatal(err)
	}
	defer database.Close()
	for _, did := range []string{"did:plc:alicefixture", "did:plc:bobfixture"} {
		addresses, err := deldb.GetVerifiedEmailAddresses(database, did)
		if err != nil {
			t.Fatal(err)
		}
		if len(addresses) != 1 {
			t.Fatalf("verified addresses for %s = %v, want one", did, addresses)
		}
	}
	var count int
	if err := database.QueryRow(`select count(*) from emails`).Scan(&count); err != nil {
		t.Fatal(err)
	}
	if count != 2 {
		t.Fatalf("email count = %d, want 2", count)
	}
}

func TestBootstrapVerifiedEmailsMarksExistingAddressVerified(t *testing.T) {
	ctx := context.Background()
	dbPath := t.TempDir() + "/deliberi.db"
	database, err := deldb.Make(ctx, dbPath)
	if err != nil {
		t.Fatal(err)
	}
	if err := deldb.InsertUnverifiedEmail(database, "did:plc:alicefixture", "other@example.test", "other-token"); err != nil {
		t.Fatal(err)
	}
	if err := deldb.InsertUnverifiedEmail(database, "did:plc:alicefixture", "alice@example.test", "fixture-token"); err != nil {
		t.Fatal(err)
	}
	if err := database.Close(); err != nil {
		t.Fatal(err)
	}

	fixturePath := t.TempDir() + "/verified-emails.jsonl"
	if err := writeFixture(fixturePath, `{"did":"did:plc:alicefixture","email":"alice@example.test"}`); err != nil {
		t.Fatal(err)
	}
	if err := bootstrapVerifiedEmails(ctx, dbPath, fixturePath); err != nil {
		t.Fatal(err)
	}

	database, err = deldb.Make(ctx, dbPath)
	if err != nil {
		t.Fatal(err)
	}
	defer database.Close()
	email, err := deldb.GetEmail(database, "did:plc:alicefixture", "alice@example.test")
	if err != nil {
		t.Fatal(err)
	}
	if !email.Verified {
		t.Fatal("existing fixture email is not verified")
	}
	if !email.Primary {
		t.Fatal("first verified fixture email is not primary")
	}
	if email.VerificationCode != "" {
		t.Fatalf("verification code = %q, want empty", email.VerificationCode)
	}
}

func writeFixture(path, contents string) error {
	return os.WriteFile(path, []byte(contents), 0o600)
}
