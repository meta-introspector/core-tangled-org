package spindle

import (
	"context"
	"net/http"
	"sync"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/tapc"
)

type jobLog struct {
	mu      sync.Mutex
	runs    map[syntax.DID]int
	current map[syntax.DID]int
	overlap bool
}

func (l *jobLog) started(did syntax.DID) int {
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.runs == nil {
		l.runs, l.current = map[syntax.DID]int{}, map[syntax.DID]int{}
	}
	l.runs[did]++
	l.current[did]++
	if l.current[did] > 1 {
		l.overlap = true
	}
	return l.runs[did]
}

func (l *jobLog) ended(did syntax.DID) {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.current[did]--
}

func (l *jobLog) count(did syntax.DID) int {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.runs[did]
}

func TestRepoJobsRunOneJobPerRepoAndOneRerunForKicksDuringIt(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	var jobs repoJobs
	var log jobLog
	gate := make(chan struct{})
	stuck, other := syntax.DID("did:plc:stuck"), syntax.DID("did:plc:other")

	var workers sync.WaitGroup
	for range 4 {
		workers.Go(func() {
			jobs.work(ctx, func(_ context.Context, did syntax.DID) {
				defer log.ended(did)
				if log.started(did) == 1 && did == stuck {
					<-gate
				}
			})
		})
	}
	t.Cleanup(func() { cancel(); workers.Wait() })

	jobs.kick(stuck)
	eventually(t, 2*time.Second, "the stuck repo's job to start", func() bool { return log.count(stuck) == 1 })

	jobs.kick(other)
	eventually(t, 2*time.Second, "another repo to run while the first is stuck", func() bool { return log.count(other) == 1 })

	for range 5 {
		jobs.kick(stuck)
	}
	time.Sleep(50 * time.Millisecond)
	if got := log.count(stuck); got != 1 {
		t.Fatalf("the stuck repo ran %d times while its job was still running", got)
	}

	close(gate)
	eventually(t, 2*time.Second, "the kicks during the job to cause a rerun", func() bool { return log.count(stuck) == 2 })
	time.Sleep(100 * time.Millisecond)
	if got := log.count(stuck); got != 2 {
		t.Fatalf("five kicks during one job ran it %d times, want one rerun", got)
	}
	if log.overlap {
		t.Fatal("two jobs for one repo ran at once")
	}
}

func markEvent(did syntax.DID, spindle string, owner syntax.DID) tapc.Event {
	manifest := org_tangled.RepoManifest{
		Spindle:     ptr(spindle),
		Declaration: &org_tangled.RepoManifest_Declaration{Owner: owner.String(), Name: "repo"},
	}
	return recordEvent(did, org_tangled.RepoManifestNSID, "self", tapc.RecordUpdateAction, manifest)
}

func TestAnEventUnderMarkOnlyCostsNoReadsAndLeavesAMarkForTheJob(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo", testBob)
	ctx := withMarkOnly(context.Background())

	if err := env.s.processEvent(ctx, markEvent(testRepoDid, env.spindleDid(), testOwner)); err != nil {
		t.Fatal(err)
	}
	if got := env.knot.count(); got != 0 {
		t.Fatalf("marking a repo cost %d knot requests", got)
	}
	if attempts, marked, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || !marked || attempts != 0 {
		t.Fatalf("mark = attempts %d, exists %v, %v, want a fresh row", attempts, marked, err)
	}
	if rows := env.rows(t); len(rows) != 0 {
		t.Fatalf("the repo was served before its job ran, rows = %+v", rows)
	}

	env.s.runRepoJob(context.Background(), testRepoDid)
	if rows := env.rows(t); len(rows) != 1 || !env.collaborator(t, testBob) {
		t.Fatalf("the job didn't serve the repo, rows = %+v", rows)
	}
	if _, marked, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || marked {
		t.Fatalf("a finished job left its mark, exists %v, %v", marked, err)
	}

	before := env.knot.count()
	env.knot.erase(testRepoDid, org_tangled.GraphCollaboratorNSID, testBob.String())
	collaborator := recordEvent(testRepoDid, org_tangled.GraphCollaboratorNSID, testBob.String(), tapc.RecordDeleteAction, nil)
	if err := env.s.processEvent(ctx, collaborator); err != nil {
		t.Fatal(err)
	}
	if got := env.knot.count(); got != before {
		t.Fatalf("a collaborator event cost %d knot requests under mark-only", got-before)
	}
	if _, marked, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || !marked {
		t.Fatalf("the collaborator event left no mark, exists %v, %v", marked, err)
	}
}

func TestAFailedJobKeepsItsMarkAndBacksOff(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo")
	env.ensure(t)
	if err := env.s.markRepo(testRepoDid); err != nil {
		t.Fatal(err)
	}

	env.knot.failing = true
	env.s.runRepoJob(context.Background(), testRepoDid)

	if attempts, marked, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || !marked || attempts != 1 {
		t.Fatalf("after a failed job: attempts %d, exists %v, %v, want one failure on the row", attempts, marked, err)
	}
	if due := pendingRetriesAt(t, env, time.Now()); len(due) != 0 {
		t.Fatalf("a failed job is due again at once: %v", due)
	}
}

func pendingRetriesAt(t *testing.T, env *ensureEnv, at time.Time) []syntax.DID {
	t.Helper()
	due, err := env.s.db.DueRepoRetries(at)
	if err != nil {
		t.Fatal(err)
	}
	return due
}

func TestAJobForADidWithNoKnotDropsItsMark(t *testing.T) {
	env := newEnsureEnv(t)
	did := syntax.DID("did:plc:noknot")
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{DID: did})
	env.s.knots = knotclient.New(dir, http.DefaultClient, true)

	ctx := withMarkOnly(context.Background())
	if err := env.s.processEvent(ctx, markEvent(did, env.spindleDid(), testOwner)); err != nil {
		t.Fatal(err)
	}
	if _, marked, err := env.s.db.RepoRetryRow(did); err != nil || !marked {
		t.Fatalf("setup: no mark, exists %v, %v", marked, err)
	}

	env.s.runRepoJob(context.Background(), did)
	if _, marked, err := env.s.db.RepoRetryRow(did); err != nil || marked {
		t.Fatalf("a did with no knot kept its mark, exists %v, %v", marked, err)
	}
}

func TestRetriesAfterOneOutageDontAllFallDueInTheSameSecond(t *testing.T) {
	d, _ := newTestSpindleDB(t)
	now := time.Unix(100000, 0)
	r := &repoRetries{now: func() time.Time { return now }}
	for i := range 60 {
		r.fail(d, syntax.DID("did:plc:out"+string(rune('a'+i%26))+string(rune('a'+i/26))))
	}

	rows, err := d.Query(`select due from repo_retries`)
	if err != nil {
		t.Fatal(err)
	}
	defer rows.Close()
	seconds := map[int64]bool{}
	for rows.Next() {
		var due int64
		if err := rows.Scan(&due); err != nil {
			t.Fatal(err)
		}
		if lo, hi := now.Add(repoRetryBase*3/4).Unix(), now.Add(repoRetryBase).Unix(); due < lo || due > hi {
			t.Fatalf("due %d is outside the jitter window %d to %d", due, lo, hi)
		}
		seconds[due] = true
	}
	if len(seconds) < 4 {
		t.Fatalf("60 retries share %d due seconds, want them spread out", len(seconds))
	}
}

func TestAPanickingRepoJobLeavesItsWorkerRunning(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	var jobs repoJobs
	var log jobLog
	poison, fine := syntax.DID("did:plc:poison"), syntax.DID("did:plc:fine")

	var workers sync.WaitGroup
	workers.Go(func() {
		jobs.work(ctx, func(_ context.Context, did syntax.DID) {
			log.started(did)
			if did == poison {
				panic("boom")
			}
		})
	})
	t.Cleanup(func() { cancel(); workers.Wait() })

	jobs.kick(poison)
	jobs.kick(fine)
	eventually(t, 5*time.Second, "the only worker to run the next repo after the panic", func() bool { return log.count(fine) == 1 })

	// a panic doesn't leave the repo stuck as running, so a kick runs it again
	jobs.kick(poison)
	eventually(t, 5*time.Second, "the poisoned repo to be kickable again", func() bool { return log.count(poison) == 2 })
}

func TestTheTickKicksEveryRepoWithWorkDueOnceAndSkipsOnesBackingOff(t *testing.T) {
	env := newEnsureEnv(t)
	now := time.Now()
	withMarks, backingOff := syntax.DID("did:plc:withmarks"), syntax.DID("did:plc:backingoff")
	for _, did := range []syntax.DID{withMarks, backingOff} {
		for _, rkey := range []string{"k1", "k2"} {
			r := db.RecordRetry{RepoDid: did, Collection: "org.tangled.track.ticket", Rkey: rkey}
			if err := env.s.db.MarkRecordDirty(r, now, 100); err != nil {
				t.Fatal(err)
			}
		}
	}
	if err := env.s.db.PutRepoRetry(backingOff, 1, now.Add(time.Hour)); err != nil {
		t.Fatal(err)
	}

	env.s.kickDueRepos()

	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	did, ok := env.s.retries.jobs.next(ctx)
	if !ok || did != withMarks {
		t.Fatalf("first kicked repo = %q, %v, want %s", did, ok, withMarks)
	}
	// two marks of one repo make one kick, a repo backing off waits for its retry
	short, stop := context.WithTimeout(context.Background(), 200*time.Millisecond)
	defer stop()
	if did, ok := env.s.retries.jobs.next(short); ok {
		t.Fatalf("a second repo %q was kicked, want only the one with marks that isn't backing off", did)
	}
}
