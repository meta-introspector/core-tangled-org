package db

import (
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

func TestMarkingARepoBumpsItsEpochAndKeepsItDue(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)

	if marked, err := d.MarkRepoDirty("did:plc:a", now, true, 10); err != nil || !marked {
		t.Fatalf("first mark = %v, %v", marked, err)
	}
	if err := d.PutRepoRetry("did:plc:a", 3, now.Add(time.Hour)); err != nil {
		t.Fatal(err)
	}
	if marked, err := d.MarkRepoDirty("did:plc:a", now, true, 10); err != nil || !marked {
		t.Fatalf("second mark = %v, %v", marked, err)
	}

	if epoch, err := d.RepoRetryEpoch("did:plc:a"); err != nil || epoch != 2 {
		t.Fatalf("epoch = %d, %v, want 2", epoch, err)
	}
	if attempts, exists, err := d.RepoRetryRow("did:plc:a"); err != nil || !exists || attempts != 3 {
		t.Fatalf("a mark reset the failure count, attempts = %d, exists %v, %v", attempts, exists, err)
	}
	if due, err := d.DueRepoRetries(now); err != nil || len(due) != 1 {
		t.Fatalf("due now = %v, %v, want the marked repo even though it was backed off an hour", due, err)
	}
}

func TestAJobOnlyClearsTheMarkItStartedFrom(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)
	d.MarkRepoDirty("did:plc:a", now, true, 10)
	started, err := d.RepoRetryEpoch("did:plc:a")
	if err != nil {
		t.Fatal(err)
	}

	// an event lands while the job runs
	d.MarkRepoDirty("did:plc:a", now, true, 10)
	if err := d.ClearRepoRetryAt("did:plc:a", started); err != nil {
		t.Fatal(err)
	}
	if _, exists, _ := d.RepoRetryRow("did:plc:a"); !exists {
		t.Fatal("the job cleared a mark that landed after it started")
	}

	current, _ := d.RepoRetryEpoch("did:plc:a")
	if err := d.ClearRepoRetryAt("did:plc:a", current); err != nil {
		t.Fatal(err)
	}
	if _, exists, _ := d.RepoRetryRow("did:plc:a"); exists {
		t.Fatal("the mark survived a job that saw it")
	}
}

func TestAnUnknownRepoOnlyGetsAMarkWhileThereIsRoom(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)
	for _, did := range []string{"did:plc:a", "did:plc:b"} {
		if marked, err := d.MarkRepoDirty(syntax.DID(did), now, false, 2); err != nil || !marked {
			t.Fatalf("mark %s = %v, %v", did, marked, err)
		}
	}

	if marked, err := d.MarkRepoDirty("did:plc:c", now, false, 2); err != nil || marked {
		t.Fatalf("an unknown repo got into a full table, marked = %v, %v", marked, err)
	}
	if marked, err := d.MarkRepoDirty("did:plc:c", now, true, 2); err != nil || !marked {
		t.Fatalf("a served repo was refused, marked = %v, %v", marked, err)
	}
	if marked, err := d.MarkRepoDirty("did:plc:a", now, false, 2); err != nil || !marked {
		t.Fatalf("a repo already in the table was refused, marked = %v, %v", marked, err)
	}
	if epoch, _ := d.RepoRetryEpoch("did:plc:a"); epoch != 2 {
		t.Fatalf("epoch = %d, want the second mark counted", epoch)
	}
}
