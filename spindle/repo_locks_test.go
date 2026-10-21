package spindle

import (
	"context"
	"fmt"
	"net/http"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/tapc"
)

// a did that lands on the same lock stripe as another, so the two share one mutex
func didSharingStripe(with syntax.DID) syntax.DID {
	for i := 0; ; i++ {
		did := syntax.DID(fmt.Sprintf("did:plc:share%d", i))
		if did != with && stripeOf(did) == stripeOf(with) {
			return did
		}
	}
}

func TestRepoLockExcludesTheSameDid(t *testing.T) {
	s := &Spindle{}
	a := syntax.DID("did:plc:locka")

	unlock := s.lockRepo(a).Unlock
	got := make(chan struct{})
	go func() {
		s.lockRepo(a).Unlock()
		close(got)
	}()
	select {
	case <-got:
		t.Fatal("a second lock on the same repo was granted while the first was held")
	case <-time.After(200 * time.Millisecond):
	}
	unlock()
	select {
	case <-got:
	case <-time.After(time.Second):
		t.Fatal("the second lock was never granted after the first was released")
	}
}

func hungPush(t *testing.T) (e *pushEnv, release func(fail bool), answers <-chan notifyAnswer) {
	t.Helper()
	e = newPushEnv(t)
	release = e.w.holdGit()
	answers = e.notifyAsync(context.Background(), e.n.s, e.firstPush(t))
	e.waitClone(t)
	return e, release, answers
}

func TestHungFetchDoesNotDelayAnUnrelatedRepo(t *testing.T) {
	e, release, answers := hungPush(t)
	defer release(false)

	other := didSharingStripe(testRepoDid)
	row := db.Repo{Knot: e.w.knotRef().Host, Owner: testOwner, Rkey: "other", RepoDid: other, Name: "other"}
	if err := e.n.s.db.AddRepo(row); err != nil {
		t.Fatal(err)
	}
	push := faultPush("refs/heads/main", zeroSha, strings.Repeat("b", 40))
	push.EventPush.PushOptions = []string{"skip-ci"}

	done := make(chan error, 1)
	go func() {
		_, err := e.n.s.NotifyEvent(context.Background(), e.w.knotRef(), other, push)
		done <- err
	}()
	select {
	case err := <-done:
		if err != nil {
			t.Fatalf("notify for the unrelated repo: %v", err)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("a notify for an unrelated repo took more than 3s while another repo's fetch hung")
	}
	release(false)
	awaitAnswer(t, answers)
}

func TestHungFetchDoesNotDelayARefreshOfTheSameRepo(t *testing.T) {
	e, release, answers := hungPush(t)
	defer release(false)

	done := make(chan error, 1)
	go func() {
		_, err := e.n.s.ensureRepo(context.Background(), e.w.knotRef(), testRepoDid)
		done <- err
	}()
	select {
	case err := <-done:
		if err != nil {
			t.Fatalf("refresh of the repo: %v", err)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("a refresh of a repo took more than 3s while its own push's fetch hung")
	}
	release(false)
	awaitAnswer(t, answers)
}

// the insert is what a wipe has to be kept from landing in the middle of
func TestPipelineInsertWaitsForTheRepoLock(t *testing.T) {
	e, release, answers := hungPush(t)
	defer release(false)

	locked := make(chan func(), 1)
	go func() { locked <- e.n.s.lockRepo(testRepoDid).Unlock }()
	var unlock func()
	select {
	case unlock = <-locked:
	case <-time.After(3 * time.Second):
		t.Fatal("the repo lock couldn't be taken while a fetch for the repo hung")
	}

	release(false)
	select {
	case a := <-answers:
		unlock()
		t.Fatalf("the push answered %q, %v while the repo lock was held", a.uri, a.err)
	case <-time.After(1500 * time.Millisecond):
	}
	e.wantPipelines(t, 0, "while the repo lock was held")

	unlock()
	if a := awaitAnswer(t, answers); a.err != nil || a.uri == "" {
		t.Fatalf("the push answered %q, %v after the lock was released, want a pipeline", a.uri, a.err)
	}
	e.wantPipelines(t, 1, "after the repo lock was released")
}

func TestConcurrentEnrolmentMakesOneRow(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo", testBob)

	var wg sync.WaitGroup
	errs := make(chan error, 8)
	for range 8 {
		wg.Go(func() {
			_, err := env.s.ensureRepo(context.Background(), env.k, testRepoDid)
			errs <- err
		})
	}
	wg.Wait()
	close(errs)
	for err := range errs {
		if err != nil {
			t.Fatalf("ensureRepo: %v", err)
		}
	}
	if rows := env.rows(t); len(rows) != 1 {
		t.Fatalf("%d repo rows after 8 concurrent enrolments, want 1: %+v", len(rows), rows)
	}
	collaborators, err := env.s.db.ListCollaboratorsByRepoDid(testRepoDid)
	if err != nil || len(collaborators) != 1 {
		t.Fatalf("collaborators = %+v, %v, want exactly one", collaborators, err)
	}
}

// a ticket or patch handler is partway through its knot io when a wipe of the repo runs
func TestPullHandlerHeldMidIoLeavesNoRowsAfterAWipe(t *testing.T) {
	e := newPullEnv(t)
	e.putTicket(testRepoDid, pullRkey, "open", testBob, true)
	e.putPatch(testRepoDid, patchOne, pullRkey, patchSha1, testBob)
	repo, err := e.n.s.servedRepo(testRepoDid)
	if err != nil || repo == nil {
		t.Fatalf("setup: the repo isn't served: %v", err)
	}
	rec := &tapc.RecordEventData{
		Did:        testRepoDid,
		Collection: syntax.NSID(org_tangled.ReviewPatchNSID),
		Rkey:       syntax.RecordKey(patchOne),
		Action:     tapc.RecordCreateAction,
		Live:       true,
	}
	retry := db.RecordRetry{RepoDid: testRepoDid, Collection: org_tangled.ReviewPatchNSID, Rkey: patchOne}

	entered, gate := make(chan struct{}), make(chan struct{})
	done := make(chan error, 1)
	go func() {
		done <- e.n.s.applyPullRecord(context.Background(), rec, retry, func(ctx context.Context, repo *db.Repo, rec *tapc.RecordEventData) error {
			close(entered)
			<-gate
			return e.n.s.applyPatch(ctx, repo, rec)
		})
	}()
	select {
	case <-entered:
	case <-time.After(5 * time.Second):
		t.Fatal("the handler never started")
	}

	if err := e.n.s.WipeRepo(context.Background(), testRepoDid, "test"); err != nil {
		t.Fatalf("wipe: %v", err)
	}
	close(gate)
	select {
	case <-done:
	case <-time.After(10 * time.Second):
		t.Fatal("the handler never finished")
	}

	for _, table := range []string{"pull_tickets", "pull_patches", "pull_events"} {
		var n int
		if err := e.n.s.db.QueryRow("select count(*) from "+table+" where repo_did = ?", testRepoDid.String()).Scan(&n); err != nil {
			t.Fatal(err)
		}
		if n != 0 {
			t.Errorf("%d rows in %s for a wiped repo, want 0", n, table)
		}
	}
}

// the first request of a kind waits on the gate, the rest go through
type gatedTransport struct {
	match func(*http.Request) bool
	// the knot answers first and the caller gets the answer only once the gate opens, so the
	// caller holds what the knot said at the time
	afterwards bool
	first      atomic.Bool
	entered    chan struct{}
	gate       chan struct{}
}

func (g *gatedTransport) RoundTrip(r *http.Request) (*http.Response, error) {
	if !g.match(r) || !g.first.CompareAndSwap(false, true) {
		return http.DefaultTransport.RoundTrip(r)
	}
	var resp *http.Response
	if g.afterwards {
		var err error
		if resp, err = http.DefaultTransport.RoundTrip(r); err != nil {
			return nil, err
		}
	}
	close(g.entered)
	select {
	case <-g.gate:
	case <-r.Context().Done():
		return nil, r.Context().Err()
	}
	if resp != nil {
		return resp, nil
	}
	return http.DefaultTransport.RoundTrip(r)
}

// a refresh that read the manifest before it changed must not undo the refresh that read it after
func TestStaleRefreshDoesNotOverwriteANewerOne(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo")
	if env.ensure(t) == nil {
		t.Fatal("setup: the repo isn't served")
	}

	gate := &gatedTransport{
		match: func(r *http.Request) bool {
			return strings.Contains(r.URL.RawQuery, "collection="+org_tangled.RepoDeclarationNSID)
		},
		entered: make(chan struct{}),
		gate:    make(chan struct{}),
	}
	env.s.knots = knotclient.New(env.s.res.Directory(), &http.Client{Transport: gate}, true)

	first := make(chan error, 1)
	go func() {
		_, err := env.s.ensureRepo(context.Background(), env.k, testRepoDid)
		first <- err
	}()
	select {
	case <-gate.entered:
	case <-time.After(5 * time.Second):
		t.Fatal("the first refresh never reached its declaration read")
	}

	// the knot stops naming this spindle, and a second refresh applies that
	env.manifest("repo", "did:web:other.example.com")
	second := make(chan error, 1)
	go func() {
		_, err := env.s.ensureRepo(context.Background(), env.k, testRepoDid)
		second <- err
	}()
	var secondErr error
	var secondDone bool
	select {
	case secondErr = <-second:
		secondDone = true
	case <-time.After(2 * time.Second):
		// a refresh that holds the lock across its reads makes the second one wait for the first
	}

	close(gate.gate)
	if err := <-first; err != nil {
		t.Fatalf("first refresh: %v", err)
	}
	if !secondDone {
		select {
		case secondErr = <-second:
		case <-time.After(5 * time.Second):
			t.Fatal("the second refresh never finished")
		}
	}
	if secondErr != nil {
		t.Fatalf("second refresh: %v", secondErr)
	}
	if rows := env.rows(t); len(rows) != 0 {
		t.Fatalf("repo rows = %+v, want none: the refresh that read the old manifest was applied after the newer one", rows)
	}
}

// the repo is served, then a refresh reads a manifest that names another spindle and parks before
// applying it, while a newer refresh reads the manifest naming this one
func TestStaleForgetDoesNotUndoANewerRegister(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo")
	if env.ensure(t) == nil {
		t.Fatal("setup: the repo isn't served")
	}

	gate := &gatedTransport{
		match: func(r *http.Request) bool {
			return strings.Contains(r.URL.RawQuery, "collection="+org_tangled.RepoManifestNSID)
		},
		afterwards: true,
		entered:    make(chan struct{}),
		gate:       make(chan struct{}),
	}
	env.manifest("repo", "did:web:other.example.com")
	env.s.knots = knotclient.New(env.s.res.Directory(), &http.Client{Transport: gate}, true)

	first := make(chan error, 1)
	go func() {
		_, err := env.s.ensureRepo(context.Background(), env.k, testRepoDid)
		first <- err
	}()
	select {
	case <-gate.entered:
	case <-time.After(5 * time.Second):
		t.Fatal("the first refresh never read the manifest")
	}

	env.manifest("repo", env.spindleDid())
	if _, err := env.s.ensureRepo(context.Background(), env.k, testRepoDid); err != nil {
		t.Fatalf("second refresh: %v", err)
	}
	close(gate.gate)
	if err := <-first; err != nil {
		t.Fatalf("first refresh: %v", err)
	}
	if rows := env.rows(t); len(rows) != 1 {
		t.Fatalf("%d repo rows, want 1: the refresh that read the old manifest forgot a repo a newer one had kept", len(rows))
	}
}

// the sequence of a turn is per did, so a stripe shared by two dids never makes one skip the other
func TestTurnsOfDidsSharingAStripeBothApply(t *testing.T) {
	env := newEnsureEnv(t)
	a := syntax.DID("did:plc:stripea")
	b := didSharingStripe(a)

	older, newer := env.s.beginTurn(a), env.s.beginTurn(b)
	for name, turn := range map[string]*repoTurn{"newer": newer, "older": older} {
		applied, err := turn.apply(func() error { return nil })
		if err != nil || !applied {
			t.Errorf("the %s turn applied=%v err=%v, want it applied", name, applied, err)
		}
	}
}

func TestOlderTurnOfTheSameDidIsSkipped(t *testing.T) {
	env := newEnsureEnv(t)
	a := syntax.DID("did:plc:turns")

	older, newer := env.s.beginTurn(a), env.s.beginTurn(a)
	if applied, err := newer.apply(func() error { return nil }); err != nil || !applied {
		t.Fatalf("the newer turn applied=%v err=%v", applied, err)
	}
	if applied, err := newer.apply(func() error { return nil }); err != nil || !applied {
		t.Fatalf("a second write of the same turn applied=%v err=%v, want it applied", applied, err)
	}
	ran := false
	if applied, err := older.apply(func() error { ran = true; return nil }); err != nil || applied || ran {
		t.Fatalf("the older turn applied=%v ran=%v err=%v, want it skipped", applied, ran, err)
	}
}

// a ticket or patch handler stuck on the knot for one repo, and another repo on its lock stripe
func TestHungPullHandlerDoesNotDelayAPushOrAPullEventOfAStripeNeighbour(t *testing.T) {
	e := newPullEnv(t)
	e.putTicket(testRepoDid, pullRkey, "open", testBob, true)
	e.putPatch(testRepoDid, patchOne, pullRkey, patchSha1, testBob)
	repo, err := e.n.s.servedRepo(testRepoDid)
	if err != nil || repo == nil {
		t.Fatalf("setup: the repo isn't served: %v", err)
	}
	neighbour := didSharingStripe(testRepoDid)
	row := db.Repo{Knot: e.knotRef().Host, Owner: testOwner, Rkey: "neighbour", RepoDid: neighbour, Name: "neighbour"}
	if err := e.n.s.db.AddRepo(row); err != nil {
		t.Fatal(err)
	}

	rec := &tapc.RecordEventData{
		Did:        testRepoDid,
		Collection: syntax.NSID(org_tangled.ReviewPatchNSID),
		Rkey:       syntax.RecordKey(patchOne),
		Action:     tapc.RecordCreateAction,
		Live:       true,
	}
	retry := db.RecordRetry{RepoDid: testRepoDid, Collection: org_tangled.ReviewPatchNSID, Rkey: patchOne}
	entered, gate := make(chan struct{}), make(chan struct{})
	done := make(chan error, 1)
	go func() {
		done <- e.n.s.applyPullRecord(context.Background(), rec, retry, func(ctx context.Context, repo *db.Repo, rec *tapc.RecordEventData) error {
			close(entered)
			<-gate
			return e.n.s.applyPatch(ctx, repo, rec)
		})
	}()
	defer func() {
		close(gate)
		<-done
	}()
	select {
	case <-entered:
	case <-time.After(5 * time.Second):
		t.Fatal("the handler never started")
	}

	push := faultPush("refs/heads/main", zeroSha, strings.Repeat("b", 40))
	push.EventPush.PushOptions = []string{"skip-ci"}
	pushed := make(chan error, 1)
	go func() {
		_, err := e.n.s.NotifyEvent(context.Background(), e.knotRef(), neighbour, push)
		pushed <- err
	}()
	select {
	case err := <-pushed:
		if err != nil {
			t.Fatalf("push for the neighbour: %v", err)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("a push for a repo on the same stripe took more than 3s while a pull handler hung on the knot")
	}

	// a pull event of the neighbour, which nobody is allowed to trigger, so it is only dropped
	patch := db.PullPatch{Rkey: "p1", Ticket: "t1", Head: patchSha1, CreatedAt: "2026-02-01T00:00:00Z"}
	ev := db.PullEvent{RepoDid: neighbour, Ticket: "t1", Author: testBob, Sender: testBob, Pull: []byte("{}"), Pipeline: "p1"}
	if err := e.n.s.db.AddPullPatch(neighbour, patch, ev); err != nil {
		t.Fatal(err)
	}
	e.n.s.retries.jobs.kick(neighbour)
	eventually(t, 5*time.Second, "the neighbour's pull event to run while a pull handler hung", func() bool {
		var n int
		if err := e.n.s.db.QueryRow("select count(*) from pull_events where repo_did = ?", neighbour.String()).Scan(&n); err != nil {
			t.Fatal(err)
		}
		return n == 0
	})
}

// two kicks and a ticker pass while a pull event is partway through its git fetch
func TestKicksDuringAPullEventDoNotRunItTwice(t *testing.T) {
	e := newPushEnv(t)
	sink := newSink(t)
	e.w.subscribe(e.n, sink, pullEvents...)
	sha := e.repo.commit(t)
	e.w.putTicket(testRepoDid, pullRkey, "open", testBob, true)
	e.w.putPatch(testRepoDid, patchOne, pullRkey, sha, testBob)

	release := e.w.holdGit()
	defer release(false)
	e.w.emitTicket(testRepoDid, pullRkey, opCreate)
	e.w.emitPatch(testRepoDid, patchOne, opCreate)
	e.waitClone(t)

	e.n.s.retries.jobs.kick(testRepoDid)
	e.n.s.retries.jobs.kick(testRepoDid)
	e.n.s.retryPulls()
	time.Sleep(500 * time.Millisecond)
	release(false)

	eventually(t, 10*time.Second, "the pull event to finish", func() bool {
		var n int
		if err := e.n.s.db.QueryRow("select count(*) from pull_events where repo_did = ?", testRepoDid.String()).Scan(&n); err != nil {
			t.Fatal(err)
		}
		return n == 0
	})
	// exactly one webhook for the one event, however many runners were kicked
	sink.expect(t, 1)
}
