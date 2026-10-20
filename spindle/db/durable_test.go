package db

import (
	"context"
	"path/filepath"
	"slices"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

func TestRepoRetriesSurviveReopen(t *testing.T) {
	path := filepath.Join(t.TempDir(), "spindle.db")
	d, err := Make(context.Background(), path)
	if err != nil {
		t.Fatal(err)
	}
	now := time.Unix(5000, 0)
	if err := d.PutRepoRetry("did:plc:a", 2, now); err != nil {
		t.Fatal(err)
	}
	if err := d.PutRepoRetry("did:plc:b", 1, now.Add(time.Hour)); err != nil {
		t.Fatal(err)
	}
	d.Close()

	d, err = Make(context.Background(), path)
	if err != nil {
		t.Fatal(err)
	}
	defer d.Close()
	if due, err := d.DueRepoRetries(now); err != nil || !slices.Equal(due, []syntax.DID{"did:plc:a"}) {
		t.Fatalf("due = %v, %v, want only a", due, err)
	}
	if n, err := d.RepoRetryAttempts("did:plc:a"); err != nil || n != 2 {
		t.Fatalf("attempts = %d, %v, want 2", n, err)
	}
	if err := d.DeleteRepoRetry("did:plc:a"); err != nil {
		t.Fatal(err)
	}
	if n, _ := d.RepoRetryAttempts("did:plc:a"); n != 0 {
		t.Fatalf("attempts after delete = %d", n)
	}
}
