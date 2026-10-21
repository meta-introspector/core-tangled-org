package spindle

import (
	"context"
	"fmt"
	"net/http"
	"slices"
	"sync"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
)

func TestARepoJobOnAHangingKnotStopsAtItsBudgetAndBacksTheRepoOff(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo")
	env.ensure(t)
	if err := env.s.markRepo(testRepoDid); err != nil {
		t.Fatal(err)
	}
	defer func(old time.Duration) { repoJobBudget = old }(repoJobBudget)
	repoJobBudget = 100 * time.Millisecond

	hang := make(chan struct{})
	var open sync.Once
	defer open.Do(func() { close(hang) })
	env.knot.beforeAnswer = func(*http.Request) { <-hang }

	finished := make(chan struct{})
	go func() {
		env.s.runRepoJob(context.Background(), testRepoDid)
		close(finished)
	}()
	select {
	case <-finished:
	case <-time.After(5 * time.Second):
		t.Fatal("a repo job on a hanging knot kept its worker far past the budget")
	}

	if attempts, marked, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || !marked || attempts != 1 {
		t.Fatalf("attempts = %d, exists %v, %v, want the repo backed off after running out of time", attempts, marked, err)
	}
	if _, due, err := env.s.db.RepoRetryDue(testRepoDid, env.s.retries.clock()); err != nil || due {
		t.Fatalf("due = %v, %v, want the repo to wait out a backoff before the next job", due, err)
	}
}

func TestARepoJobWorksThroughALimitedNumberOfMarksThenYieldsItsWorker(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo")
	env.ensure(t)
	const marks = recordMarksPerJob + 50
	for i := range marks {
		r := db.RecordRetry{RepoDid: testRepoDid, Collection: org_tangled.TrackTicketNSID, Rkey: fmt.Sprintf("3kticket%05d", i)}
		if err := env.s.db.MarkRecordDirty(r, time.Now(), recordMarksPerRepo); err != nil {
			t.Fatal(err)
		}
	}

	env.s.runRepoJob(context.Background(), testRepoDid)

	if left := dueRecords(t, env); len(left) != 50 {
		t.Fatalf("%d record marks left, want the %d past the per-job limit", len(left), 50)
	}
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	if did, ok := env.s.retries.jobs.next(ctx); !ok || did != testRepoDid {
		t.Fatalf("next job = %q, %v, want the repo queued again for the rest of its marks", did, ok)
	}
}

// a pool of the given size whose repos belong to the knots given, for the fair share tests
func fairJobs(pool int, knots map[syntax.DID]string) *repoJobs {
	j := &repoJobs{}
	j.configure(pool, func(did syntax.DID) string { return knots[did] })
	return j
}

// n repos on one knot, named so they sort in the order they were kicked
func reposOn(knot string, n int, knots map[syntax.DID]string) []syntax.DID {
	var dids []syntax.DID
	for i := range n {
		did := syntax.DID(fmt.Sprintf("did:plc:%s%03d", knot, i))
		knots[did] = knot
		dids = append(dids, did)
	}
	return dids
}

// takes jobs without finishing any, until none is allowed to start
func startAll(t *testing.T, j *repoJobs, knots map[syntax.DID]string) (started []syntax.DID, perKnot map[string]int) {
	t.Helper()
	perKnot = map[string]int{}
	for {
		ctx, cancel := context.WithTimeout(context.Background(), 100*time.Millisecond)
		did, ok := j.next(ctx)
		cancel()
		if !ok {
			return started, perKnot
		}
		started = append(started, did)
		perKnot[knots[did]]++
	}
}

func TestAnIdlePoolLetsOneKnotRunEveryWorker(t *testing.T) {
	knots := map[syntax.DID]string{}
	j := fairJobs(8, knots)
	for _, did := range reposOn("a", 12, knots) {
		j.kick(did)
	}
	if started, _ := startAll(t, j, knots); len(started) != 8 {
		t.Fatalf("%d jobs started on a pool of 8 with only one knot waiting, want all 8", len(started))
	}
}

func TestKnotsWithJobsWaitingEachGetAnEqualShare(t *testing.T) {
	knots := map[syntax.DID]string{}
	j := fairJobs(8, knots)
	for _, did := range reposOn("a", 8, knots) {
		j.kick(did)
	}
	for _, did := range reposOn("b", 8, knots) {
		j.kick(did)
	}
	_, perKnot := startAll(t, j, knots)
	if perKnot["a"] != 4 || perKnot["b"] != 4 {
		t.Fatalf("running per knot = %v, want 4 each while both have jobs waiting", perKnot)
	}
}

func TestASlowKnotWithManyReposCantHoldMoreThanItsShareWhileAnotherKnotWaits(t *testing.T) {
	knots := map[syntax.DID]string{}
	j := fairJobs(8, knots)
	for _, did := range reposOn("hostile", 30, knots) {
		j.kick(did)
	}
	healthy := reposOn("healthy", 1, knots)[0]
	j.kick(healthy)

	// the first five that start: the hostile knot is capped at its share and the healthy one is next
	var firstFive []syntax.DID
	var hostile int
	for range 5 {
		ctx, cancel := context.WithTimeout(context.Background(), time.Second)
		did, ok := j.next(ctx)
		cancel()
		if !ok {
			t.Fatalf("only %d jobs started, want the healthy knot's repo to get a worker", len(firstFive))
		}
		firstFive = append(firstFive, did)
		if knots[did] == "hostile" {
			hostile++
		}
	}
	if hostile != 4 || !slices.Contains(firstFive, healthy) {
		t.Fatalf("hostile knot started %d of the first 5 (%v), want 4 and the healthy repo among them", hostile, firstFive)
	}
}

func TestAFinishedJobGivesItsSlotToAWaitingOne(t *testing.T) {
	knots := map[syntax.DID]string{}
	j := fairJobs(8, knots)
	a := reposOn("a", 5, knots)
	for _, did := range a {
		j.kick(did)
	}
	for _, did := range reposOn("b", 5, knots) {
		j.kick(did)
	}
	started, perKnot := startAll(t, j, knots)
	if perKnot["a"] != 4 {
		t.Fatalf("running per knot = %v, want knot a at its share of 4", perKnot)
	}

	j.finish(started[0])
	ctx, cancel := context.WithTimeout(context.Background(), time.Second)
	defer cancel()
	if _, ok := j.next(ctx); !ok {
		t.Fatal("a finished job didn't free a slot for a waiting one")
	}
}

func TestReposThatArentServedYetShareASmallerSliceOfTheIdlePool(t *testing.T) {
	knots := map[syntax.DID]string{}
	j := fairJobs(8, knots)
	for _, did := range reposOn("", 10, knots) {
		j.kick(did)
	}
	if started, _ := startAll(t, j, knots); len(started) != 4 {
		t.Fatalf("%d jobs for repos that aren't served started, want half the pool", len(started))
	}
}

func TestTheRepoJobWorkerCountComesFromTheConfig(t *testing.T) {
	env := newEnsureEnv(t)
	if got := env.s.repoJobWorkerCount(); got != defaultRepoJobWorkers {
		t.Fatalf("workers = %d with nothing configured, want the default %d", got, defaultRepoJobWorkers)
	}
	env.s.cfg.Server.RepoJobWorkers = 7
	if got := env.s.repoJobWorkerCount(); got != 7 {
		t.Fatalf("workers = %d, want the configured 7", got)
	}
}
