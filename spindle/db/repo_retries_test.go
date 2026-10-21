package db

import (
	"slices"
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
	if due, err := d.DueRepoRetries(now); err != nil || len(due) != 0 {
		t.Fatalf("due now = %v, %v, want a mark on a failed repo to wait a few seconds", due, err)
	}
	if due, err := d.DueRepoRetries(now.Add(failedMarkDelay)); err != nil || len(due) != 1 {
		t.Fatalf("due after the mark delay = %v, %v, want the marked repo, not the whole backoff", due, err)
	}
}

func TestAMarkOnARepoThatNeverFailedIsDueAtOnce(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)
	if marked, err := d.MarkRepoDirty("did:plc:a", now, true, 10); err != nil || !marked {
		t.Fatalf("mark = %v, %v", marked, err)
	}
	if due, err := d.DueRepoRetries(now); err != nil || len(due) != 1 {
		t.Fatalf("due now = %v, %v, want a fresh mark due at once", due, err)
	}
}

func TestAMarkOnARecordThatFailedWaitsAFewSecondsNotItsBackoff(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)
	r := RecordRetry{RepoDid: "did:plc:a", Collection: "org.tangled.track.ticket", Rkey: "k"}
	if err := d.PutRecordRetry(r, 2, now.Add(time.Hour)); err != nil {
		t.Fatal(err)
	}
	if err := d.MarkRecordDirty(r, now, 10); err != nil {
		t.Fatal(err)
	}
	if marks, err := d.DueRecordMarksOf("did:plc:a", now); err != nil || len(marks) != 0 {
		t.Fatalf("due marks = %+v, %v, want a re-marked record to wait a few seconds", marks, err)
	}
	if marks, err := d.DueRecordMarksOf("did:plc:a", now.Add(failedMarkDelay)); err != nil || len(marks) != 1 {
		t.Fatalf("due marks after the delay = %+v, %v, want the record, not the whole backoff", marks, err)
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

	// a mark that lands mid job has to survive the clear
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

func TestARepoOverItsMarkCapDropsItsOwnOldestAndNobodyElses(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)
	mark := func(repo syntax.DID, rkey string, at time.Time) {
		t.Helper()
		if err := d.MarkRecordDirty(RecordRetry{RepoDid: repo, Collection: "c", Rkey: rkey}, at, 3); err != nil {
			t.Fatal(err)
		}
	}
	for i, rkey := range []string{"1", "2", "3"} {
		mark("did:plc:a", rkey, now.Add(time.Duration(i)*time.Millisecond))
	}
	mark("did:plc:b", "1", now)

	mark("did:plc:a", "4", now.Add(3*time.Millisecond))
	mark("did:plc:a", "3", now.Add(4*time.Millisecond))

	marks, err := d.DueRecordMarksOf("did:plc:a", now)
	if err != nil {
		t.Fatal(err)
	}
	var got []string
	for _, m := range marks {
		got = append(got, m.Rkey)
	}
	slices.Sort(got)
	if !slices.Equal(got, []string{"2", "3", "4"}) {
		t.Fatalf("repo a's marks = %v, want its oldest dropped to make room for the newest", got)
	}
	if marks, err := d.DueRecordMarksOf("did:plc:b", now); err != nil || len(marks) != 1 {
		t.Fatalf("repo b's marks = %+v, %v, want repo a's flood to leave them alone", marks, err)
	}
}

func TestAFullTableOfOtherReposNeverRefusesARepoItsMark(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)
	if _, err := d.Exec(`insert into record_retries (repo_did, collection, rkey, attempts, due, epoch)
		with recursive n(i) as (select 0 union all select i + 1 from n where i < 30000)
		select 'did:plc:flood' || (i % 40), 'c', 'k' || i, 0, 0, 1 from n`); err != nil {
		t.Fatal(err)
	}
	r := RecordRetry{RepoDid: "did:plc:legit", Collection: "c", Rkey: "1"}
	if err := d.MarkRecordDirty(r, now, 1000); err != nil {
		t.Fatal(err)
	}
	if marks, err := d.DueRecordMarksOf("did:plc:legit", now); err != nil || len(marks) != 1 {
		t.Fatalf("marks = %+v, %v, want the mark of a repo that isn't flooding to get in", marks, err)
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
	if err := d.MarkRecordDirty(r, now, 10); err != nil {
		t.Fatal(err)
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

	if err := d.MarkRecordDirty(r, now.Add(time.Millisecond), 10); err != nil {
		t.Fatal(err)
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

func TestAFullTableOfFailingRowsStillTakesALegitUnknownRepo(t *testing.T) {
	d := newTestDB(t)
	now := time.Unix(5000, 0)
	for i, did := range []syntax.DID{"did:plc:a", "did:plc:b", "did:plc:c"} {
		if marked, err := d.MarkRepoDirty(did, now.Add(time.Duration(i)*time.Millisecond), false, 3); err != nil || !marked {
			t.Fatalf("mark of %s = %v, %v", did, marked, err)
		}
		if err := d.PutRepoRetry(did, 2, now.Add(time.Hour)); err != nil {
			t.Fatal(err)
		}
	}

	if marked, err := d.MarkRepoDirty("did:plc:new", now.Add(time.Second), false, 3); err != nil || !marked {
		t.Fatalf("a new unknown repo's mark = %v, %v, want it in even though the table of failing ones is full", marked, err)
	}
	if _, exists, err := d.RepoRetryRow("did:plc:a"); err != nil || exists {
		t.Fatalf("the oldest failing row is still there, exists %v, %v", exists, err)
	}
	if n, err := d.CountRepoRetries(); err != nil || n != 3 {
		t.Fatalf("rows = %d, %v, want the table still at its cap of 3", n, err)
	}
}
