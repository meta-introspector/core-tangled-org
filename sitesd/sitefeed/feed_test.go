package sitefeed

import (
	"context"
	"encoding/base64"
	"encoding/json"
	"errors"
	"strings"
	"sync"
	"testing"
	"time"

	"tangled.org/core/jetstream"
	"tangled.org/core/log"
	"tangled.org/core/sitesd/cloudflare"
	"tangled.org/core/sitesd/config"
	"tangled.org/core/sitesd/models"
	"tangled.org/core/sitesd/reposync"
	"tangled.org/core/sitesd/worker"
)

const (
	feedTestHost      = "knot.invalid"
	feedTestOtherHost = "other.knot.invalid"
	feedTestRepoDid   = "did:plc:limpet"
	feedTestOwner     = "did:plc:akshay"
	feedTestSha       = "bcfa6359b037bc411e9626260cc3dd9a28408d2c"
	feedTestSha256    = "ff499e37d7c8387c9f7b140f1aa349a65d57efdb1184101c2b027d504a2577ca"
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

// snapshot is the org.tangled.git.refs/self record as jetstream hands it over
func snapshot(t *testing.T, op string, lines ...string) *jetstream.Event {
	t.Helper()
	record, err := json.Marshal(map[string]any{
		"$type":         refsCollection,
		"defaultBranch": "main",
		"refs":          map[string]string{"$bytes": base64.RawStdEncoding.EncodeToString([]byte(strings.Join(lines, "\n") + "\n"))},
	})
	if err != nil {
		t.Fatal(err)
	}
	return &jetstream.Event{Did: feedTestRepoDid, Kind: jetstream.EventKindCommit, Commit: &jetstream.Commit{
		Operation:  op,
		Collection: refsCollection,
		RKey:       refsRkey,
		Record:     record,
	}}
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
	f := New(nil, &config.Config{}, enabledCf(t), &worker.Client{}, reposync.New(), context.Background(), []string{feedTestHost}, log.New("test"))
	f.deploy = d.hook(deployErr)
	f.record = r.hook()
	f.retry = time.Millisecond
	return f, d, r
}

func TestFeedSnapshotDeploysTheSiteBranch(t *testing.T) {
	f, d, r := feedFor(t, nil)
	f.fetchCtx = func(context.Context, string) (*worker.DeployContext, error) {
		return ctxFor(), nil
	}

	evt := snapshot(t, jetstream.CommitOperationUpdate,
		feedTestOtherSha+" refs/heads/other",
		feedTestSha+" refs/heads/main",
		feedTestOtherSha+" refs/tags/v1")
	if err := f.handle(context.Background(), evt); err != nil {
		t.Fatalf("handle: %v", err)
	}
	pollFor(t, "the deploy call", func() bool { return len(d.got()) == 1 })
	if calls := d.got(); calls[0] != (deployCall{repoDid: feedTestRepoDid, branch: "main", dir: "/"}) {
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
	if deploy.Status != models.SiteDeployStatusSuccess || deploy.Trigger != models.SiteDeployTriggerPush {
		t.Errorf("deploy row = %+v, want a successful push", deploy)
	}
	if deploy.CommitSHA != feedTestSha || deploy.Branch != "main" || deploy.Dir != "/" {
		t.Errorf("deploy row = %+v, want main's sha, branch and dir", deploy)
	}
}

func TestFeedSkipsSnapshotsThatDontDeploy(t *testing.T) {
	foreign := func(mutate func(*jetstream.Event)) func(*testing.T) *jetstream.Event {
		return func(t *testing.T) *jetstream.Event {
			evt := snapshot(t, jetstream.CommitOperationCreate, feedTestSha+" refs/heads/main")
			mutate(evt)
			return evt
		}
	}
	for _, tc := range []struct {
		name string
		ctx  *worker.DeployContext
		evt  func(*testing.T) *jetstream.Event
	}{
		{
			name: "the site branch isn't in the snapshot",
			ctx:  ctxFor(),
			evt: func(t *testing.T) *jetstream.Event {
				return snapshot(t, jetstream.CommitOperationUpdate, feedTestSha+" refs/heads/other", feedTestSha+" refs/tags/main")
			},
		},
		{
			name: "no site config",
			evt: func(t *testing.T) *jetstream.Event {
				return snapshot(t, jetstream.CommitOperationCreate, feedTestSha+" refs/heads/main")
			},
		},
		{
			name: "repo on a knot sitesd doesn't deploy from",
			ctx:  ctxFor(func(dc *worker.DeployContext) { dc.Knot = feedTestOtherHost }),
			evt: func(t *testing.T) *jetstream.Event {
				return snapshot(t, jetstream.CommitOperationCreate, feedTestSha+" refs/heads/main")
			},
		},
		{
			name: "deleted snapshot",
			ctx:  ctxFor(),
			evt:  foreign(func(e *jetstream.Event) { e.Commit.Operation = jetstream.CommitOperationDelete; e.Commit.Record = nil }),
		},
		{
			name: "another collection",
			ctx:  ctxFor(),
			evt:  foreign(func(e *jetstream.Event) { e.Commit.Collection = "org.tangled.repo.manifest" }),
		},
		{
			name: "another rkey",
			ctx:  ctxFor(),
			evt:  foreign(func(e *jetstream.Event) { e.Commit.RKey = "other" }),
		},
		{
			name: "account event",
			ctx:  ctxFor(),
			evt:  foreign(func(e *jetstream.Event) { e.Kind = jetstream.EventKindAccount; e.Commit = nil }),
		},
		{
			name: "garbage record",
			ctx:  ctxFor(),
			evt:  foreign(func(e *jetstream.Event) { e.Commit.Record = json.RawMessage(`{"refs":{"$bytes":"!!"}}`) }),
		},
		{
			name: "a sha that isn't an object id",
			ctx:  ctxFor(),
			evt: func(t *testing.T) *jetstream.Event {
				return snapshot(t, jetstream.CommitOperationCreate, "nothex refs/heads/main")
			},
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			f, d, _ := feedFor(t, nil)
			f.fetchCtx = func(context.Context, string) (*worker.DeployContext, error) {
				return tc.ctx, nil
			}
			if err := f.handle(context.Background(), tc.evt(t)); err != nil {
				t.Errorf("handle: %v", err)
			}
			if calls := d.got(); len(calls) != 0 {
				t.Errorf("deploys = %v, want none", calls)
			}
		})
	}
}

func TestFeedWithNoKnotsDeploysFromEveryKnot(t *testing.T) {
	f, d, _ := feedFor(t, nil)
	f.knots = nil
	f.fetchCtx = func(context.Context, string) (*worker.DeployContext, error) {
		return ctxFor(func(dc *worker.DeployContext) { dc.Knot = feedTestOtherHost }), nil
	}
	if err := f.handle(context.Background(), snapshot(t, jetstream.CommitOperationUpdate, feedTestSha+" refs/heads/main")); err != nil {
		t.Fatalf("handle: %v", err)
	}
	pollFor(t, "the deploy from another knot", func() bool { return len(d.got()) == 1 })
}

func TestFeedWaitsOutAWorkerOutage(t *testing.T) {
	f, d, _ := feedFor(t, nil)
	var asked int
	f.fetchCtx = func(context.Context, string) (*worker.DeployContext, error) {
		asked++
		if asked < 3 {
			return nil, errBoom
		}
		return ctxFor(), nil
	}
	if err := f.handle(context.Background(), snapshot(t, jetstream.CommitOperationUpdate, feedTestSha+" refs/heads/main")); err != nil {
		t.Fatalf("handle: %v", err)
	}
	pollFor(t, "the deploy after the worker came back", func() bool { return len(d.got()) == 1 })
}

func TestFeedOutageEndsWithTheStream(t *testing.T) {
	f, d, _ := feedFor(t, nil)
	f.fetchCtx = func(context.Context, string) (*worker.DeployContext, error) {
		return nil, errBoom
	}
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Millisecond)
	defer cancel()
	if err := f.handle(ctx, snapshot(t, jetstream.CommitOperationUpdate, feedTestSha+" refs/heads/main")); err == nil {
		t.Fatal("handle returned cleanly while the worker was down, so the cursor would move past the push")
	}
	if calls := d.got(); len(calls) != 0 {
		t.Errorf("deploys = %v, want none while the worker is down", calls)
	}
}

func TestFeedSkipsARefusedRepoWithoutStalling(t *testing.T) {
	f, d, _ := feedFor(t, nil)
	var asked int
	f.fetchCtx = func(context.Context, string) (*worker.DeployContext, error) {
		asked++
		return nil, &worker.Error{StatusCode: 403, Name: "NotOwner", NSID: "org.tangled.temp.repo.getDeployContext"}
	}
	if err := f.handle(context.Background(), snapshot(t, jetstream.CommitOperationUpdate, feedTestSha+" refs/heads/main")); err != nil {
		t.Fatalf("one repo's refusal stalled the stream: %v", err)
	}
	if asked != 1 {
		t.Errorf("worker asked %d times, want once for a refusal that won't change", asked)
	}
	if calls := d.got(); len(calls) != 0 {
		t.Fatalf("unauthorized repo was deployed: %v", calls)
	}
}

func TestBranchHeads(t *testing.T) {
	blob := strings.Join([]string{
		feedTestSha + " refs/heads/main",
		feedTestSha256 + " refs/heads/sha256",
		strings.ToUpper(feedTestOtherSha) + " refs/heads/shouting",
		feedTestOtherSha + " refs/tags/v1",
		feedTestOtherSha + " refs/heads/",
		"",
	}, "\n")
	raw, _ := json.Marshal(map[string]any{"refs": map[string]string{"$bytes": base64.RawStdEncoding.EncodeToString([]byte(blob))}})
	heads, err := branchHeads(raw)
	if err != nil {
		t.Fatalf("branchHeads: %v", err)
	}
	want := map[string]string{"main": feedTestSha, "sha256": feedTestSha256}
	if len(heads) != len(want) || heads["main"] != want["main"] || heads["sha256"] != want["sha256"] {
		t.Errorf("heads = %v, want %v", heads, want)
	}
}

// at://did:plc:nabched6glrnfsrsudl6j2ym/org.tangled.git.refs/self, from the knot
const nabchedRefsRecord = `{"$type":"org.tangled.git.refs","defaultBranch":"main","refs":{"$bytes":"ZTMwYWRmYjUwZDM4ZGY3NGM5ZjFjM2ViODE5OTkzZGRiNjIyZGY4ZiByZWZzL2hlYWRzL2FyY2hpdmUvcGRzLXJlcGFpci1yZXNlYXJjaC0yMDI2MTAyMAoxMmY0NzUxOGVlYzE1MmJiOWQ3OWY1ZDU4ZGZmMTU2NjBjNzk4NzNjIHJlZnMvaGVhZHMvYXJjaGl2ZS9wcmVleGlzdGluZy10eXBlYWhlYWQtd29yay0yMDI2MTAyMAo3ZDE3N2M2OGE5NmI4NTUwMWM4ZWExNmNlMWVhNTkxYTg1YjYwZGMzIHJlZnMvaGVhZHMvY29kZXgvYnJhbmQtbmV3LWFjY291bnQtZG93bnJhbmsKM2Y5ZGY1NmRlMDUwYzkzZjY5MzRmOTNiNDczNTNlMTMwM2ZlNGFmZSByZWZzL2hlYWRzL2NvZGV4L2Z1bGwtbmFtZS1yZWNhbGwKNTQ4N2UzZjgzMDUzOTcxZmI0ZjNmMDRhNjhhZjQxMzUwN2RjNWU0OCByZWZzL2hlYWRzL2NvZGV4L25hdGl2ZS1jb21wYWN0aW9uCjhjY2YzNGUzYmJlNjA1YWE0NDEzMjM2MWI3NDE4NGMxMTk5MmVmMDcgcmVmcy9oZWFkcy9jb2RleC9vdmVybGF5LXJhbmtpbmcKZDdlZWQ2YWE2OTU5N2E3MmY1NzNjZmUyMjc1MTIzYmY4Y2FjNmJmMiByZWZzL2hlYWRzL2NvZGV4L3JhbmtpbmctZXhwbGFpbmVyCmM2YTdmOTE1ZmNkMmM5MTE2ZGZlMDU0NTlkMThlODJlZjA2MGU2ZTggcmVmcy9oZWFkcy9jb2RleC90YW50aXZ5LWN1dG92ZXItcmVhZGluZXNzCmEzNjVmYzhmYWZkZTM5YTdiNTBhNjNhYjllYmMxMmJmMmIyODU3OGMgcmVmcy9oZWFkcy9jb2RleC93aXAtcHJlLWppbXJheS1jbGVhbnVwCjZmZDExMzE0NjJhYTdiYmZjMDQ5MjQ3YjFkM2Q3M2MxOGI4ODYxNmUgcmVmcy9oZWFkcy9tYWluCmU1M2Y4YzMyOTdhMTIxZWY3NzFhYzAzMjhiNTE4M2NiMDA4Y2VmM2UgcmVmcy90YWdzL2NvbXBhY3QtY2FuZGlkYXRlLTM4ZTBhMjcKNjBiYmYwMjJlZWEwMjU5ODJiNjg0NjEyNDc4NjE4ODcxNGZjYzhhMCByZWZzL3RhZ3MvY29tcGFjdC1jYW5kaWRhdGUtY2MyZDVhMQo4YzI0ODg3YmJlZDNkYWI4OGNlYmVkMWRmODBmYTQ3YTgxODgxYzE4IHJlZnMvdGFncy9wZHMtY29tcGFjdC0zMWVjMTQyLTIwMjYxMDIwCg"}}`

// hydrant uses jacquard to make json records. jacquard adds padding to $bytes.
func TestBranchHeadsPaddedBytes(t *testing.T) {
	var record map[string]any
	if err := json.Unmarshal([]byte(nabchedRefsRecord), &record); err != nil {
		t.Fatal(err)
	}
	refs := record["refs"].(map[string]any)
	unpadded := refs["$bytes"].(string)
	blob, err := base64.RawStdEncoding.DecodeString(unpadded)
	if err != nil {
		t.Fatal(err)
	}
	refs["$bytes"] = base64.StdEncoding.EncodeToString(blob)
	raw, _ := json.Marshal(record)

	heads, err := branchHeads(raw)
	if err != nil {
		t.Fatalf("branchHeads: %v", err)
	}
	if want := "6fd1131462aa7bbfc049247b1d3d73c18b88616e"; heads["main"] != want {
		t.Errorf("main = %q, want %q", heads["main"], want)
	}
}

func TestCursorWithoutRedisStartsFromNow(t *testing.T) {
	db := cursorDB{}
	if _, err := db.GetLastTimeUs(); err == nil {
		t.Error("a cursor came back with no redis to keep it in")
	}
	if err := db.SaveLastTimeUs(1); err != nil {
		t.Errorf("save without redis: %v", err)
	}
}

func TestFeedTrigger_RecordsDeployFailure(t *testing.T) {
	f, d, r := feedFor(t, errBoom)
	f.fetchCtx = func(_ context.Context, repoDid string) (*worker.DeployContext, error) {
		return ctxFor(), nil
	}

	f.maybeDeploy(context.Background(), ctxFor(), "main", feedTestSha)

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

func TestFeedTrigger_LastPushWinsOverARacingDeploy(t *testing.T) {
	f, _, r := feedFor(t, nil)
	f.fetchCtx = func(_ context.Context, repoDid string) (*worker.DeployContext, error) {
		return ctxFor(), nil
	}

	unlock, err := f.locks.Lock(context.Background(), feedTestRepoDid)
	if err != nil {
		t.Fatal(err)
	}
	f.maybeDeploy(context.Background(), ctxFor(), "main", feedTestSha)
	f.maybeDeploy(context.Background(), ctxFor(), "main", feedTestOtherSha)
	unlock()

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

	f.maybeDeploy(context.Background(), ctxFor(), "main", feedTestSha)
	f.maybeDeploy(context.Background(), ctxFor(), "main", feedTestSha)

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
	sha := feedTestSha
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
	sha := feedTestSha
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
	if err := f.maybeDeploy(context.Background(), ctxFor(), "main", feedTestSha); err != nil {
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
	if err := f.maybeDeploy(context.Background(), ctxFor(), "main", feedTestSha); !errors.Is(err, context.Canceled) {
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
	if err := f.maybeDeploy(context.Background(), ctxFor(), "main", feedTestSha); err != nil {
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
