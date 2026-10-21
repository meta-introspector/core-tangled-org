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
	first, err := d.RepoRetryEpoch("did:plc:a")
	if err != nil {
		t.Fatal(err)
	}
	if err := d.PutRepoRetry("did:plc:a", 3, now.Add(time.Hour)); err != nil {
		t.Fatal(err)
	}
	if marked, err := d.MarkRepoDirty("did:plc:a", now, true, 10); err != nil || !marked {
		t.Fatalf("second mark = %v, %v", marked, err)
	}

	if epoch, err := d.RepoRetryEpoch("did:plc:a"); err != nil || epoch != first+1 {
		t.Fatalf("epoch = %d, %v, want %d", epoch, err, first+1)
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
	before, _ := d.RepoRetryEpoch("did:plc:a")
	if marked, err := d.MarkRepoDirty("did:plc:a", now, false, 2); err != nil || !marked {
		t.Fatalf("a repo already in the table was refused, marked = %v, %v", marked, err)
	}
	if epoch, _ := d.RepoRetryEpoch("did:plc:a"); epoch <= before {
		t.Fatalf("epoch = %d, want the second mark counted after %d", epoch, before)
	}
}

func TestAJobOnlyClearsTheRecordMarkItStartedFrom(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)
	r := RecordRetry{RepoDid: "did:plc:a", Collection: "org.tangled.track.ticket", Rkey: "3k1"}
	d.MarkRecordDirty(r, now, 10)
	started, err := d.RecordRetryEpoch(r)
	if err != nil || started == 0 {
		t.Fatalf("epoch = %d, %v, want one", started, err)
	}

	d.MarkRecordDirty(r, now, 10)
	if err := d.ClearRecordRetryAt(r, started); err != nil {
		t.Fatal(err)
	}
	marks, err := d.DueRecordMarksOf("did:plc:a", now)
	if err != nil || len(marks) != 1 || marks[0].Epoch <= started {
		t.Fatalf("marks = %+v, %v, want the re-marked record to survive with an epoch past %d", marks, err, started)
	}

	if err := d.ClearRecordRetryAt(r, marks[0].Epoch); err != nil {
		t.Fatal(err)
	}
	if marks, _ := d.DueRecordMarksOf("did:plc:a", now); len(marks) != 0 {
		t.Fatalf("marks = %+v, want none after a job that saw the latest", marks)
	}
}

func TestANewRecordMarkIsRefusedWhenTheTableIsFull(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)
	first := RecordRetry{RepoDid: "did:plc:a", Collection: "c", Rkey: "1"}
	second := RecordRetry{RepoDid: "did:plc:a", Collection: "c", Rkey: "2"}
	if marked, err := d.MarkRecordDirty(first, now, 1); err != nil || !marked {
		t.Fatalf("first mark = %v, %v", marked, err)
	}
	if marked, err := d.MarkRecordDirty(second, now, 1); err != nil || marked {
		t.Fatalf("a new record got into a full table, marked = %v, %v", marked, err)
	}
	if marked, err := d.MarkRecordDirty(first, now, 1); err != nil || !marked {
		t.Fatalf("a record already in the table was refused, marked = %v, %v", marked, err)
	}
}

func TestAMarkMadeAfterAClearHasAnEpochNoEarlierJobHolds(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)
	if marked, err := d.MarkRepoDirty("did:plc:a", now, true, 10); err != nil || !marked {
		t.Fatalf("first mark = %v, %v", marked, err)
	}
	stale, err := d.RepoRetryEpoch("did:plc:a")
	if err != nil || stale == 0 {
		t.Fatalf("epoch = %d, %v", stale, err)
	}
	if err := d.ClearRepoRetryAt("did:plc:a", stale); err != nil {
		t.Fatal(err)
	}
	if _, exists, err := d.RepoRetryRow("did:plc:a"); err != nil || exists {
		t.Fatalf("setup: the clear left the row, exists %v, %v", exists, err)
	}

	if marked, err := d.MarkRepoDirty("did:plc:a", now.Add(time.Millisecond), true, 10); err != nil || !marked {
		t.Fatalf("second mark = %v, %v", marked, err)
	}
	fresh, err := d.RepoRetryEpoch("did:plc:a")
	if err != nil || fresh == stale {
		t.Fatalf("the recreated row has epoch %d again, %v, so a job that held %d can clear it", fresh, err, stale)
	}
	if err := d.ClearRepoRetryAt("did:plc:a", stale); err != nil {
		t.Fatal(err)
	}
	if _, exists, _ := d.RepoRetryRow("did:plc:a"); !exists {
		t.Fatal("a clear from before the row was deleted took the new mark with it")
	}
}

func TestARecordMarkMadeAfterAClearHasAnEpochNoEarlierJobHolds(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)
	r := RecordRetry{RepoDid: "did:plc:a", Collection: "c", Rkey: "1"}
	if marked, err := d.MarkRecordDirty(r, now, 10); err != nil || !marked {
		t.Fatalf("first mark = %v, %v", marked, err)
	}
	stale, err := d.RecordRetryEpoch(r)
	if err != nil || stale == 0 {
		t.Fatalf("epoch = %d, %v", stale, err)
	}
	if err := d.ClearRecordRetryAt(r, stale); err != nil {
		t.Fatal(err)
	}
	if marks, err := d.DueRecordMarksOf("did:plc:a", now.Add(time.Second)); err != nil || len(marks) != 0 {
		t.Fatalf("setup: the clear left the mark, %+v, %v", marks, err)
	}

	if marked, err := d.MarkRecordDirty(r, now.Add(time.Millisecond), 10); err != nil || !marked {
		t.Fatalf("second mark = %v, %v", marked, err)
	}
	fresh, err := d.RecordRetryEpoch(r)
	if err != nil || fresh == stale {
		t.Fatalf("the recreated mark has epoch %d again, %v, so a job that held %d can clear it", fresh, err, stale)
	}
	if err := d.ClearRecordRetryAt(r, stale); err != nil {
		t.Fatal(err)
	}
	if marks, _ := d.DueRecordMarksOf("did:plc:a", now.Add(time.Second)); len(marks) != 1 {
		t.Fatalf("marks = %+v, a clear from before the row was deleted took the new mark with it", marks)
	}
}
