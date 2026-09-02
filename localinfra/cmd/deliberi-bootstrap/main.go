package main

import (
	"bufio"
	"context"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"net/mail"
	"os"
	"strings"

	"github.com/bluesky-social/indigo/atproto/syntax"
	deldb "tangled.org/core/deliberi/db"
)

const maxVerifiedEmailFixtures = 1000

type verifiedEmailFixture struct {
	DID   string `json:"did"`
	Email string `json:"email"`
}

func main() {
	dbPath := flag.String("db-path", os.Getenv("DELIBERI_DB_PATH"), "path to the Deliberi SQLite database")
	fixturePath := flag.String("file", "", "path to the verified email JSONL fixture")
	flag.Parse()
	if *dbPath == "" || *fixturePath == "" {
		fmt.Fprintln(os.Stderr, "both --db-path and --file are required")
		os.Exit(2)
	}
	if err := bootstrapVerifiedEmails(context.Background(), *dbPath, *fixturePath); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func parseVerifiedEmailFixtures(r io.Reader) ([]verifiedEmailFixture, error) {
	scanner := bufio.NewScanner(r)
	fixtures := make([]verifiedEmailFixture, 0)
	seenEmails := make(map[string]string)
	for lineNumber := 1; scanner.Scan(); lineNumber++ {
		line := strings.TrimSpace(scanner.Text())
		if line == "" {
			continue
		}
		if len(fixtures) >= maxVerifiedEmailFixtures {
			return nil, fmt.Errorf("verified email fixture contains more than %d entries", maxVerifiedEmailFixtures)
		}

		var fixture verifiedEmailFixture
		if err := json.Unmarshal([]byte(line), &fixture); err != nil {
			return nil, fmt.Errorf("verified email fixture line %d: %w", lineNumber, err)
		}
		did, err := syntax.ParseDID(fixture.DID)
		if err != nil {
			return nil, fmt.Errorf("verified email fixture line %d has invalid DID: %w", lineNumber, err)
		}
		fixture.DID = did.String()
		fixture.Email = strings.ToLower(strings.TrimSpace(fixture.Email))
		address, err := mail.ParseAddress(fixture.Email)
		if err != nil || address.Name != "" || address.Address != fixture.Email {
			return nil, fmt.Errorf("verified email fixture line %d has invalid email address", lineNumber)
		}
		if owner, ok := seenEmails[fixture.Email]; ok {
			if owner != fixture.DID {
				return nil, fmt.Errorf("verified email fixture assigns %s to both %s and %s", fixture.Email, owner, fixture.DID)
			}
			continue
		}
		seenEmails[fixture.Email] = fixture.DID
		fixtures = append(fixtures, fixture)
	}
	if err := scanner.Err(); err != nil {
		return nil, fmt.Errorf("reading verified email fixture: %w", err)
	}
	if len(fixtures) == 0 {
		return nil, fmt.Errorf("verified email fixture contains no entries")
	}
	return fixtures, nil
}

func bootstrapVerifiedEmails(ctx context.Context, dbPath, fixturePath string) error {
	file, err := os.Open(fixturePath)
	if err != nil {
		return fmt.Errorf("opening verified email fixture: %w", err)
	}
	defer file.Close()
	fixtures, err := parseVerifiedEmailFixtures(file)
	if err != nil {
		return err
	}

	database, err := deldb.Make(ctx, dbPath)
	if err != nil {
		return fmt.Errorf("initializing db: %w", err)
	}
	defer database.Close()
	tx, err := database.BeginTx(ctx, nil)
	if err != nil {
		return fmt.Errorf("starting verified email fixture transaction: %w", err)
	}
	defer tx.Rollback()

	for _, fixture := range fixtures {
		if _, err := tx.Exec(`
			insert into emails (did, email, verified, is_primary, verification_code)
			values (?, ?, true, false, '')
			on conflict(did, email) do update set verified = true, verification_code = ''`,
			fixture.DID, fixture.Email); err != nil {
			return fmt.Errorf("upserting %s for %s: %w", fixture.Email, fixture.DID, err)
		}
		var hasPrimary bool
		if err := tx.QueryRow(`select exists(select 1 from emails where did = ? and verified = true and is_primary = true)`, fixture.DID).Scan(&hasPrimary); err != nil {
			return fmt.Errorf("checking primary email for %s: %w", fixture.DID, err)
		}
		if !hasPrimary {
			if err := deldb.MakeEmailPrimary(tx, fixture.DID, fixture.Email); err != nil {
				return fmt.Errorf("making %s primary for %s: %w", fixture.Email, fixture.DID, err)
			}
		}
	}
	if err := tx.Commit(); err != nil {
		return fmt.Errorf("committing verified email fixtures: %w", err)
	}
	return nil
}
