package sitefeed

import (
	"bytes"
	"context"
	"errors"
	"sync"
	"testing"
	"time"

	"tangled.org/core/appview/models"
	"tangled.org/core/knotfeed"
	"tangled.org/core/log"
	"tangled.org/core/sitesd/cloudflare"
	"tangled.org/core/sitesd/config"
	"tangled.org/core/sitesd/reposync"
	"tangled.org/core/sitesd/worker"
	"tangled.org/core/tapc"

	cbg "github.com/whyrusleeping/cbor-gen"
)

const (
	feedTestHost      = "knot.invalid"
	feedTestOtherHost = "other.knot.invalid"
	feedTestRepoDid   = "did:plc:limpet"
	feedTestOwner     = "did:plc:akshay"
	feedTestSha       = "bcfa6359b037bc411e9626260cc3dd9a28408d2c"
	feedTestOtherSha  = "9eab6c4f29bc9e609ec52888cd6a4ef716b567c9"
)

var errBoom = errors.New("boom")

func enabledCf(t *testing.T) *cloudflare.Client {
	t.Helper()
	cf, err := cloudflare.New(&config.Config{Cloudflare: config.Cloudflare{
		AccountId: "acct",
		R2:        config.R2Config{Bucket: "bucket"},
	}})
	if err != nil {
		t.Fatalf("cloudflare.New: %v", err)
	}
	return cf
}

func ctxFor(overrides ...func(*worker.DeployContext)) *worker.DeployContext {
	dc := &worker.DeployContext{
		RepoDid:  feedTestRepoDid,
		OwnerDid: feedTestOwner,
		Name:     "anemone",
		Rkey:     "abc",
		Knot:     feedTestHost,
		Branch:   "main",
		Dir:      "/",
	}
	for _, o := range overrides {
		o(dc)
	}
	return dc
}

type deployCall struct {
	repoDid string
	branch  string
	dir     string
}

type deployRecorder struct {
	mu    sync.Mutex
	calls []deployCall
}

func (r *deployRecorder) hook(err error) func(context.Context, *cloudflare.Client, *config.Config, *models.Repo, string, string) error {
	return func(_ context.Context, _ *cloudflare.Client, _ *config.Config, repo *models.Repo, branch, dir string) error {
		r.mu.Lock()
		r.calls = append(r.calls, deployCall{repoDid: repo.RepoDid, branch: branch, dir: dir})
		r.mu.Unlock()
		return err
	}
}

func (r *deployRecorder) got() []deployCall {
	r.mu.Lock()
	defer r.mu.Unlock()
	return append([]deployCall(nil), r.calls...)
}

type recordRecorder struct {
	mu    sync.Mutex
	rows  []*models.SiteDeploy
	error error
}

func (r *recordRecorder) hook() func(context.Context, *worker.Client, *models.SiteDeploy) error {
	return func(_ context.Context, _ *worker.Client, deploy *models.SiteDeploy) error {
		r.mu.Lock()
		r.rows = append(r.rows, deploy)
		r.mu.Unlock()
		return r.error
	}
}

func (r *recordRecorder) got() []*models.SiteDeploy {
	r.mu.Lock()
	defer r.mu.Unlock()
	return append([]*models.SiteDeploy(nil), r.rows...)
}

func writeText(w *bytes.Buffer, s string) {
	if err := cbg.CborWriteHeader(w, cbg.MajTextString, uint64(len(s))); err != nil {
		w.Reset()
	}
	w.WriteString(s)
}

func encodeRefRecord(t *testing.T, sha string) []byte {
	t.Helper()
	var out bytes.Buffer
	if err := cbg.CborWriteHeader(&out, cbg.MajMap, 1); err != nil {
		t.Fatalf("map header: %v", err)
	}
	writeText(&out, "sha")
	writeText(&out, sha)
	return out.Bytes()
}

func refOpFor(t *testing.T, refname string, action tapc.RecordAction, sha string) knotfeed.RecordOp {
	t.Helper()
	rkey, _ := knotfeed.EscapeRefname(refname)
	op := knotfeed.RecordOp{Action: action, Collection: knotfeed.GitRefCollection, Rkey: rkey}
	if sha != "" {
		op.Bytes = encodeRefRecord(t, sha)
	}
	return op
}

func object(t *testing.T, hex string) knotfeed.ObjectID {
	t.Helper()
	sha, ok := knotfeed.ParseObjectID(hex)
	if !ok {
		t.Fatalf("ParseObjectID(%q)", hex)
	}
	return sha
}

func pollFor(t *testing.T, what string, ready func() bool) {
	t.Helper()
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		if ready() {
			return
		}
		time.Sleep(5 * time.Millisecond)
	}
	t.Fatalf("%s never appeared", what)
}

func feedFor(t *testing.T, deployErr error) (*Feed, *deployRecorder, *recordRecorder) {
	t.Helper()
	d := &deployRecorder{}
	r := &recordRecorder{}
	f := New(nil, &config.Config{}, enabledCf(t), &worker.Client{}, reposync.New(), context.Background(), log.New("test"))
	f.deploy = d.hook(deployErr)
	f.record = r.hook()
	t.Cleanup(func() {
		f.Unsubscribe(feedTestHost)
		f.Unsubscribe(feedTestOtherHost)
	})
	return f, d, r
}

func TestSitefeedCursorContinuesAppviewKey(t *testing.T) {
	f, _, _ := feedFor(t, nil)
	if got := f.cursorKey(feedTestHost); got != "sitefeed:cursor:"+feedTestHost {
		t.Fatalf("sitefeed cursor = %q", got)
	}
}

func TestFeedRefOp_BranchMatchTriggersDeploy(t *testing.T) {
	f, d, r := feedFor(t, nil)
	f.fetchCtx = func(_ context.Context, repoDid string) (*worker.DeployContext, error) {
		return ctxFor(), nil
	}

	f.refOp(context.Background(), feedTestHost, feedTestRepoDid, refOpFor(t, "refs/heads/main", tapc.RecordCreateAction, feedTestSha))
	pollFor(t, "the deploy call", func() bool { return len(d.got()) == 1 })
	calls := d.got()
	if calls[0] != (deployCall{repoDid: feedTestRepoDid, branch: "main", dir: "/"}) {
		t.Fatalf("deploys = %+v, want one push on main", calls)
	}

	var deploy *models.SiteDeploy
	pollFor(t, "the deploy record", func() bool {
		rows := r.got()
		if len(rows) > 0 {
			deploy = rows[0]
			return true
		}
		return false
	})
	if deploy.Status != models.SiteDeployStatusSuccess {
		t.Errorf("status = %q, want success", deploy.Status)
	}
	if deploy.Trigger != models.SiteDeployTriggerPush {
		t.Errorf("trigger = %q, want push", deploy.Trigger)
	}
	if deploy.CommitSHA != feedTestSha || deploy.Branch != "main" || deploy.Dir != "/" {
		t.Errorf("deploy row = %+v, want the pushed sha, branch and dir", deploy)
	}
}

func TestFeedSkipsNonDeployingOps(t *testing.T) {
	for _, tc := range []struct {
		name string
		ctx  *worker.DeployContext
		op   func(*testing.T, *Feed, *deployRecorder)
	}{
		{
			name: "push to a branch other than the site branch",
			ctx:  ctxFor(),
			op: func(_ *testing.T, f *Feed, _ *deployRecorder) {
				f.maybeDeploy(context.Background(), ctxFor(), "other", object(t, feedTestSha))
			},
		},
		{
			name: "push without a site config",
			ctx:  nil,
			op: func(t *testing.T, f *Feed, _ *deployRecorder) {
				f.refOp(context.Background(), feedTestHost, feedTestRepoDid, refOpFor(t, "refs/heads/main", tapc.RecordCreateAction, feedTestSha))
			},
		},
		{
			name: "tag push",
			ctx:  ctxFor(),
			op: func(t *testing.T, f *Feed, _ *deployRecorder) {
				f.refOp(context.Background(), feedTestHost, feedTestRepoDid, refOpFor(t, "refs/tags/v1", tapc.RecordCreateAction, feedTestSha))
			},
		},
		{
			name: "deleted ref",
			ctx:  ctxFor(),
			op: func(t *testing.T, f *Feed, _ *deployRecorder) {
				f.refOp(context.Background(), feedTestHost, feedTestRepoDid, refOpFor(t, "refs/heads/main", tapc.RecordDeleteAction, ""))
			},
		},
		{
			name: "record from a knot that doesn't host the repo",
			ctx:  ctxFor(func(dc *worker.DeployContext) { dc.Knot = feedTestOtherHost }),
			op: func(t *testing.T, f *Feed, _ *deployRecorder) {
				f.refOp(context.Background(), feedTestHost, feedTestRepoDid, refOpFor(t, "refs/heads/main", tapc.RecordCreateAction, feedTestSha))
			},
		},
		{
			name: "repo missing",
			ctx:  nil,
			op: func(t *testing.T, f *Feed, _ *deployRecorder) {
				f.refOp(context.Background(), feedTestHost, "did:plc:unknown", refOpFor(t, "refs/heads/main", tapc.RecordCreateAction, feedTestSha))
			},
		},
		{
			name: "garbage rkey",
			ctx:  ctxFor(),
			op: func(_ *testing.T, f *Feed, _ *deployRecorder) {
				f.refOp(context.Background(), feedTestHost, feedTestRepoDid, knotfeed.RecordOp{Action: tapc.RecordCreateAction, Collection: knotfeed.GitRefCollection, Rkey: "~zz", Bytes: []byte{0xff}})
			},
		},
		{
			name: "garbage record bytes",
			ctx:  ctxFor(),
			op: func(_ *testing.T, f *Feed, _ *deployRecorder) {
				f.refOp(context.Background(), feedTestHost, feedTestRepoDid, knotfeed.RecordOp{Action: tapc.RecordCreateAction, Collection: knotfeed.GitRefCollection, Rkey: "refs~2fheads~2fmain", Bytes: []byte{0xff}})
			},
		},
		{
			name: "commit with only foreign collections",
			ctx:  ctxFor(),
			op: func(t *testing.T, f *Feed, _ *deployRecorder) {
				msg := knotfeed.Message{Type: knotfeed.TypeCommit, Commit: &knotfeed.Commit{
					Repo: feedTestRepoDid,
					Seq:  7,
					Records: []knotfeed.RecordOp{
						{Action: tapc.RecordCreateAction, Collection: "sh.tangled.repo", Rkey: "abc", Bytes: []byte("x")},
					},
				}}
				if err := f.handle(feedTestHost)(context.Background(), msg); err != nil {
					t.Errorf("handle: %v", err)
				}
			},
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			f, d, _ := feedFor(t, nil)
			f.fetchCtx = func(_ context.Context, repoDid string) (*worker.DeployContext, error) {
				return tc.ctx, nil
			}
			tc.op(t, f, d)
			if calls := d.got(); len(calls) != 0 {
				t.Errorf("deploys = %v, want none", calls)
			}
		})
	}
}

func TestFeedTrigger_RecordsDeployFailure(t *testing.T) {
	f, d, r := feedFor(t, errBoom)
	f.fetchCtx = func(_ context.Context, repoDid string) (*worker.DeployContext, error) {
		return ctxFor(), nil
	}

	f.maybeDeploy(context.Background(), ctxFor(), "main", object(t, feedTestSha))

	pollFor(t, "the deploy call", func() bool { return len(d.got()) == 1 })
	var deploy *models.SiteDeploy
	pollFor(t, "the deploy record", func() bool {
		rows := r.got()
		if len(rows) > 0 {
			deploy = rows[0]
			return true
		}
		return false
	})
	if deploy.Status != models.SiteDeployStatusFailure {
		t.Errorf("status = %q, want failure", deploy.Status)
	}
	if deploy.Error != "boom" {
		t.Errorf("error = %q, want the sync failure text", deploy.Error)
	}
}

func TestFeedHandleFailsTheCommitWhenTheWorkerIsDown(t *testing.T) {
	f, d, _ := feedFor(t, nil)
	f.fetchCtx = func(_ context.Context, repoDid string) (*worker.DeployContext, error) {
		return nil, errBoom
	}

	msg := knotfeed.Message{Type: knotfeed.TypeCommit, Commit: &knotfeed.Commit{
		Repo: feedTestRepoDid,
		Seq:  9,
		Records: []knotfeed.RecordOp{
			refOpFor(t, "refs/heads/main", tapc.RecordCreateAction, feedTestSha),
		},
	}}
	if err := f.handle(feedTestHost)(context.Background(), msg); err == nil {
		t.Fatal("handle accepted a commit while the worker was unreachable; the cursor would advance past a dropped deploy")
	}
	if calls := d.got(); len(calls) != 0 {
		t.Errorf("deploys = %v, want none while the worker is down", calls)
	}
}

func TestFeedSkipsOneRepoRefusalWithoutStallingKnot(t *testing.T) {
	f, d, _ := feedFor(t, nil)
	msg := knotfeed.Message{Type: knotfeed.TypeCommit, Commit: &knotfeed.Commit{
		Repo: feedTestRepoDid,
		Seq:  9,
		Records: []knotfeed.RecordOp{
			refOpFor(t, "refs/heads/main", tapc.RecordCreateAction, feedTestSha),
		},
	}}
	f.fetchCtx = func(context.Context, string) (*worker.DeployContext, error) {
		return nil, &worker.Error{StatusCode: 403, Name: "NotOwner", NSID: "org.tangled.temp.repo.getDeployContext"}
	}
	if err := f.handle(feedTestHost)(context.Background(), msg); err != nil {
		t.Fatalf("one repo's permanent refusal stalled the knot feed: %v", err)
	}
	f.fetchCtx = func(context.Context, string) (*worker.DeployContext, error) {
		return nil, &worker.Error{StatusCode: 503, Name: "OwnershipUnverifiable", NSID: "org.tangled.temp.repo.getDeployContext"}
	}
	if err := f.handle(feedTestHost)(context.Background(), msg); err == nil {
		t.Fatal("transient resolver failure advanced the cursor")
	}
	if calls := d.got(); len(calls) != 0 {
		t.Fatalf("unauthorized repo was deployed: %v", calls)
	}
}

func TestFeedSubscribeDeduplicatesAndUnsubscribes(t *testing.T) {
	f := New(nil, &config.Config{}, nil, &worker.Client{}, reposync.New(), context.Background(), log.New("test"))
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	f.Subscribe(ctx, feedTestHost)
	f.Subscribe(ctx, feedTestHost)

	f.mu.Lock()
	count := len(f.sources)
	f.mu.Unlock()
	if count != 1 {
		t.Fatalf("sources = %d, want 1 after a duplicate subscribe", count)
	}

	f.Unsubscribe(feedTestHost)
	f.mu.Lock()
	count = len(f.sources)
	f.mu.Unlock()
	if count != 0 {
		t.Fatalf("sources = %d, want 0 after unsubscribe", count)
	}

	f.Unsubscribe(feedTestOtherHost)
	f.mu.Lock()
	count = len(f.sources)
	f.mu.Unlock()
	if count != 0 {
		t.Fatalf("sources = %d, want 0 after unsubscribing a host with no source", count)
	}
}

func TestFeedTrigger_LastPushWinsOverARacingDeploy(t *testing.T) {
	f, _, r := feedFor(t, nil)
	f.fetchCtx = func(_ context.Context, repoDid string) (*worker.DeployContext, error) {
		return ctxFor(), nil
	}

	f.maybeDeploy(context.Background(), ctxFor(), "main", object(t, feedTestSha))
	f.maybeDeploy(context.Background(), ctxFor(), "main", object(t, feedTestOtherSha))

	var winner *models.SiteDeploy
	pollFor(t, "a successful deploy record for the later push", func() bool {
		rows := r.got()
		if len(rows) == 0 {
			return false
		}
		winner = rows[len(rows)-1]
		return winner.CommitSHA == feedTestOtherSha && winner.Status == models.SiteDeployStatusSuccess
	})
	rows := r.got()
	if len(rows) != 1 {
		t.Errorf("deploy records = %d, want exactly 1 (the superseded push must never deploy)", len(rows))
	}
}

func TestFeedTrigger_DuplicateSameShaDeploysOnce(t *testing.T) {
	f, _, r := feedFor(t, nil)
	f.fetchCtx = func(_ context.Context, repoDid string) (*worker.DeployContext, error) {
		return ctxFor(), nil
	}

	f.maybeDeploy(context.Background(), ctxFor(), "main", object(t, feedTestSha))
	f.maybeDeploy(context.Background(), ctxFor(), "main", object(t, feedTestSha))

	pollFor(t, "a deploy record for the push", func() bool {
		return len(r.got()) > 0
	})
	rows := r.got()
	if len(rows) != 1 {
		t.Errorf("deploy records = %d, want exactly 1 for a duplicated same-SHA frame", len(rows))
	}
}

func TestFailedPushCanRetrySameCommit(t *testing.T) {
	f, d, r := feedFor(t, errBoom)
	sha := object(t, feedTestSha)
	if err := f.maybeDeploy(context.Background(), ctxFor(), "main", sha); err != nil {
		t.Fatal(err)
	}
	pollFor(t, "first failed push record", func() bool { return len(r.got()) == 1 })
	unlock, err := f.locks.Lock(context.Background(), feedTestRepoDid)
	if err != nil {
		t.Fatal(err)
	}
	unlock()

	if err := f.maybeDeploy(context.Background(), ctxFor(), "main", sha); err != nil {
		t.Fatal(err)
	}
	pollFor(t, "retry of failed commit", func() bool { return len(d.got()) == 2 })
	pollFor(t, "second failed push record", func() bool { return len(r.got()) == 2 })
	for _, row := range r.got() {
		if row.Status != models.SiteDeployStatusFailure {
			t.Fatalf("retry row status = %q, want failure", row.Status)
		}
	}
}

func TestUnrecordedPushCanRetrySameCommit(t *testing.T) {
	f, d, r := feedFor(t, nil)
	r.error = errBoom
	sha := object(t, feedTestSha)
	if err := f.maybeDeploy(context.Background(), ctxFor(), "main", sha); err != nil {
		t.Fatal(err)
	}
	pollFor(t, "first failed history write", func() bool { return len(r.got()) == 1 })
	unlock, err := f.locks.Lock(context.Background(), feedTestRepoDid)
	if err != nil {
		t.Fatal(err)
	}
	unlock()
	if err := f.maybeDeploy(context.Background(), ctxFor(), "main", sha); err != nil {
		t.Fatal(err)
	}
	pollFor(t, "retry after failed history write", func() bool { return len(d.got()) == 2 })
}

func TestFeedShutdownCancelsPushAndKeepsItsFailureRecord(t *testing.T) {
	f, _, r := feedFor(t, nil)
	base, cancel := context.WithCancel(context.Background())
	f.deployCtx = base
	started := make(chan struct{})
	f.deploy = func(ctx context.Context, _ *cloudflare.Client, _ *config.Config, _ *models.Repo, _, _ string) error {
		close(started)
		<-ctx.Done()
		return ctx.Err()
	}
	if err := f.maybeDeploy(context.Background(), ctxFor(), "main", object(t, feedTestSha)); err != nil {
		t.Fatal(err)
	}
	select {
	case <-started:
	case <-time.After(time.Second):
		t.Fatal("push never started")
	}
	cancel()
	drained := make(chan struct{})
	go func() { f.locks.Drain(); close(drained) }()
	select {
	case <-drained:
	case <-time.After(time.Second):
		t.Fatal("cancelled push did not drain")
	}
	rows := r.got()
	if len(rows) != 1 || rows[0].Status != models.SiteDeployStatusFailure {
		t.Fatalf("cancelled push history = %v, want one failure", rows)
	}
}

func TestFeedDrainDoesNotAdvanceCursorPastPush(t *testing.T) {
	f, _, _ := feedFor(t, nil)
	f.locks.Drain()
	if err := f.maybeDeploy(context.Background(), ctxFor(), "main", object(t, feedTestSha)); !errors.Is(err, context.Canceled) {
		t.Fatalf("push during drain = %v, want retryable cancellation", err)
	}
}

func TestFeedDrainWaitsForPushDeploy(t *testing.T) {
	f, _, _ := feedFor(t, nil)
	started := make(chan struct{})
	release := make(chan struct{})
	f.deploy = func(context.Context, *cloudflare.Client, *config.Config, *models.Repo, string, string) error {
		close(started)
		<-release
		return nil
	}
	if err := f.maybeDeploy(context.Background(), ctxFor(), "main", object(t, feedTestSha)); err != nil {
		t.Fatalf("maybeDeploy: %v", err)
	}
	select {
	case <-started:
	case <-time.After(time.Second):
		t.Fatal("push deploy did not start")
	}
	drained := make(chan struct{})
	go func() {
		f.locks.Drain()
		close(drained)
	}()
	select {
	case <-drained:
		t.Fatal("drain returned during a push deploy")
	case <-time.After(20 * time.Millisecond):
	}
	close(release)
	select {
	case <-drained:
	case <-time.After(time.Second):
		t.Fatal("drain never observed the push deploy finishing")
	}
}
