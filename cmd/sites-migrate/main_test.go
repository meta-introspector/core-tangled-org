package main

import (
	"context"
	"errors"
	"path/filepath"
	"strings"
	"testing"

	appviewdb "tangled.org/core/appview/db"
)

func TestImportScriptDoesNotEraseLiveClaims(t *testing.T) {
	db, err := appviewdb.Make(context.Background(), filepath.Join(t.TempDir(), "appview.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()

	script, _, err := buildSQL(context.Background(), db)
	if err != nil {
		t.Fatal(err)
	}
	if strings.Contains(strings.ToUpper(script), "DELETE FROM") {
		t.Fatal("migration script can erase the D1 backfill")
	}
}

func TestImportRequiresEmptyD1(t *testing.T) {
	counts := map[string]int{"domain_claims": 1}
	count := func(table string) (int, error) { return counts[table], nil }
	if err := emptyImportTarget(count); err == nil || !strings.Contains(err.Error(), "domain_claims") {
		t.Fatalf("existing backfilled claim accepted: %v", err)
	}
	counts["domain_claims"] = 0
	if err := emptyImportTarget(count); err != nil {
		t.Fatalf("empty target rejected: %v", err)
	}
	boom := errors.New("D1 unavailable")
	if err := emptyImportTarget(func(string) (int, error) { return 0, boom }); !errors.Is(err, boom) {
		t.Fatalf("failed D1 preflight accepted: %v", err)
	}
}
