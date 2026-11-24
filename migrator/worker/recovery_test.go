package worker

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"tangled.org/core/migrator/config"
	"tangled.org/core/migrator/crypto"
	"tangled.org/core/migrator/db"
	"tangled.org/core/migrator/git"
	"tangled.org/core/migrator/gitserver"
	migratoroauth "tangled.org/core/migrator/oauth"
)

type crashMarker struct{}

// panicking with this stands in for the process dying mid-step
var jobCrash = new(crashMarker)

func interruptJob(t *testing.T, pool *WorkerPool, job *db.Job, batch *db.Batch) {
	t.Helper()
	defer func() {
		if r := recover(); r != jobCrash {
			t.Fatalf("expected a simulated crash, got %v", r)
		}
	}()
	pool.executeJob(context.Background(), job, batch)
}

func restart(t *testing.T, pool *WorkerPool, cfg *config.Config, runner git.CommandRunner, knot KnotClient) *WorkerPool {
	t.Helper()
	restarted, err := NewWorkerPool(pool.db, cfg, nil, runner, knot, pool.logger)
	if err != nil {
		t.Fatal(err)
	}
	restarted.pollInterval = pool.pollInterval
	if err := restarted.startupRecovery(context.Background()); err != nil {
		t.Fatal(err)
	}
	return restarted
}

const mirrorOID = "abababababababababababababababababababababababababababababababab"

func stageMirror(mirror, source string) error {
	path := filepath.Join(mirror, "lfs", "objects", mirrorOID[:2], mirrorOID[2:4], mirrorOID)
	if err := os.MkdirAll(filepath.Dir(path), 0700); err != nil {
		return err
	}
	return os.WriteFile(path, []byte(source), 0600)
}

func fetchMirror(server http.Handler, source string) *httptest.ResponseRecorder {
	rec := httptest.NewRecorder()
	server.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, source+"/info/lfs/objects/"+mirrorOID, nil))
	return rec
}

type stagingRunner struct{ fakeRunner }

func (r *stagingRunner) Run(ctx context.Context, dir string, env []string, name string, args ...string) (string, error) {
	if len(args) == 4 && args[0] == "clone" {
		r.runs = append(r.runs, name+" "+strings.Join(args, " "))
		return "", stageMirror(args[3], args[2])
	}
	return r.fakeRunner.Run(ctx, dir, env, name, args...)
}

type fetchingKnot struct {
	fakeKnot
	git    http.Handler
	source string
	state  string
	poll   func()
	repos  int
}

func (k *fetchingKnot) CreateRepo(ctx context.Context, ownerDid, knotDid, name, description, sourceURL string, privateTarget bool) (string, error) {
	switch {
	case k.state == "":
		k.repos++
		k.source, k.state = sourceURL, migratoroauth.ImportFetching
	case k.state == migratoroauth.ImportFailed:
		k.source, k.state = sourceURL, migratoroauth.ImportFetching
	case k.source != sourceURL:
		return "", migratoroauth.ErrRepoExists
	}
	return k.fakeKnot.CreateRepo(ctx, ownerDid, knotDid, name, description, sourceURL, privateTarget)
}

func (k *fetchingKnot) ImportStatus(_ context.Context, _, _, repoDid string, _ bool) (string, error) {
	if k.poll != nil {
		k.poll()
	}
	if k.state == "" || repoDid != k.repoDid {
		return "", fmt.Errorf(`%w: knot getImportStatus returned HTTP 404: {"error":"RepoNotFound"}`, migratoroauth.ErrRepoNotFound)
	}
	if k.state == migratoroauth.ImportFetching {
		k.state = migratoroauth.ImportFailed
		if k.git == nil || fetchMirror(k.git, k.source).Code == http.StatusOK {
			k.state = migratoroauth.ImportPresent
		}
	}
	return k.state, nil
}

func TestARestartKeepsServingAPrivateImportTheKnotIsFetching(t *testing.T) {
	ctx := context.Background()
	runner := &stagingRunner{}
	knot := &fetchingKnot{}
	pool, database, cfg := setupTestWorker(t, runner, knot)
	knot.git = gitserver.New(database, cfg)
	job, batch := createAndClaimPrivate(t, database, cfg)
	knot.poll = func() { panic(jobCrash) }
	interruptJob(t, pool, job, batch)
	knot.poll = nil

	restarted := restart(t, pool, cfg, runner, knot)
	job, batch, err := database.ClaimNextQueuedJob(ctx)
	if err != nil || job == nil {
		t.Fatalf("claim after restart: job=%v err=%v", job, err)
	}
	restarted.executeJob(ctx, job, batch)

	got, _, err := database.GetJob(ctx, job.ID)
	if err != nil {
		t.Fatal(err)
	}
	if got.Status != db.StatusCompleted || len(runner.runs) != 1 {
		t.Fatalf("the restart cut off the knot's fetch: status=%s clones=%d", got.Status, len(runner.runs))
	}
	if fetchMirror(knot.git, knot.source).Code != http.StatusNotFound {
		t.Fatal("the capability outlived the job")
	}
}

func TestARestartAdoptsTheRepoWhoseCreateAnswerWasLost(t *testing.T) {
	for _, private := range []bool{false, true} {
		t.Run(fmt.Sprintf("private=%v", private), func(t *testing.T) {
			ctx := context.Background()
			runner := &stagingRunner{}
			knot := &fetchingKnot{}
			pool, database, cfg := setupTestWorker(t, runner, knot)
			var job *db.Job
			var batch *db.Batch
			if private {
				knot.git = gitserver.New(database, cfg)
				job, batch = createAndClaimPrivate(t, database, cfg)
			} else {
				job, batch = createAndClaim(t, database)
			}
			knot.onCreate = func(string) { panic(jobCrash) }
			interruptJob(t, pool, job, batch)
			knot.onCreate = nil

			restarted := restart(t, pool, cfg, runner, knot)
			job, batch, err := database.ClaimNextQueuedJob(ctx)
			if err != nil || job == nil {
				t.Fatalf("claim after restart: job=%v err=%v", job, err)
			}
			restarted.executeJob(ctx, job, batch)

			got, _, err := database.GetJob(ctx, job.ID)
			if err != nil {
				t.Fatal(err)
			}
			if got.Status != db.StatusCompleted || got.RepoDid != knot.repoDid || knot.repos != 1 {
				t.Fatalf("status=%s repo=%q error=%q, knot holds %d repos", got.Status, got.RepoDid, valueOrEmpty(got.Error), knot.repos)
			}
		})
	}
}

func resolvesCapability(database *db.DB, job *db.Job) bool {
	if job.CapabilityToken == nil {
		return false
	}
	_, err := database.ResolveJobCapability(context.Background(), *job.CapabilityToken, job.Name)
	return err == nil
}

func valueOrEmpty(s *string) string {
	if s == nil {
		return ""
	}
	return *s
}

func TestAReimportAfterTheOwnerDeletedTheRepoCreatesAFreshOne(t *testing.T) {
	ctx := context.Background()
	knot := &fetchingKnot{}
	pool, database, _ := setupTestWorker(t, &fakeRunner{}, knot)
	job, batch := createAndClaim(t, database)
	pool.executeJob(ctx, job, batch)
	knot.state, knot.repoDid = "", "did:plc:fresh"

	again := batchInput(nil, false)
	again.ID, again.RequestID = "again", "again"
	job, batch = claimOne(t, database, again)
	pool.executeJob(ctx, job, batch)

	got, _, err := database.GetJob(ctx, job.ID)
	if err != nil {
		t.Fatal(err)
	}
	if got.Status != db.StatusCompleted || got.RepoDid != "did:plc:fresh" {
		t.Fatalf("status=%s repo=%q error=%q", got.Status, got.RepoDid, valueOrEmpty(got.Error))
	}
}

func TestAJobWhoseRepoWasDeletedSaysSoInsteadOfRetrying(t *testing.T) {
	ctx := context.Background()
	knot := &fetchingKnot{}
	pool, database, cfg := setupTestWorker(t, &fakeRunner{}, knot)
	job, batch := createAndClaim(t, database)
	knot.poll = func() { panic(jobCrash) }
	interruptJob(t, pool, job, batch)
	knot.poll, knot.state = nil, ""

	restarted := restart(t, pool, cfg, &fakeRunner{}, knot)
	job, batch, err := database.ClaimNextQueuedJob(ctx)
	if err != nil || job == nil {
		t.Fatalf("claim after restart: job=%v err=%v", job, err)
	}
	restarted.executeJob(ctx, job, batch)

	got, _, err := database.GetJob(ctx, job.ID)
	if err != nil {
		t.Fatal(err)
	}
	if got.Status != db.StatusFailed || valueOrEmpty(got.Error) != deletedRepoMessage {
		t.Fatalf("status=%s error=%q", got.Status, valueOrEmpty(got.Error))
	}
}

func TestARetryAdoptsTheRepoItsLastAttemptLostTheAnswerFor(t *testing.T) {
	ctx := context.Background()
	runner := &stagingRunner{}
	knot := &fetchingKnot{}
	pool, database, cfg := setupTestWorker(t, runner, knot)
	knot.git = gitserver.New(database, cfg)
	job, batch := createAndClaimPrivate(t, database, cfg)
	job.Attempts = MaxAttempts
	knot.createErr = errors.New("connection reset by peer")
	pool.executeJob(ctx, job, batch)
	knot.createErr = nil

	got, _, err := database.GetJob(ctx, job.ID)
	if err != nil || got.Status != db.StatusFailed {
		t.Fatalf("last attempt: status=%v err=%v", got.Status, err)
	}
	sealed, err := crypto.Encrypt(cfg.ParsedMasterKey, "ghp_fresh", crypto.ComputeAAD("did:plc:alice", "batch", "request"))
	if err != nil {
		t.Fatal(err)
	}
	if _, _, err := database.RequeueJob(ctx, job.ID, "did:plc:alice", &sealed); err != nil {
		t.Fatal(err)
	}
	job, batch, err = database.ClaimNextQueuedJob(ctx)
	if err != nil || job == nil {
		t.Fatalf("claim after retry: job=%v err=%v", job, err)
	}
	pool.executeJob(ctx, job, batch)

	got, _, err = database.GetJob(ctx, job.ID)
	if err != nil {
		t.Fatal(err)
	}
	if got.Status != db.StatusCompleted || got.RepoDid != knot.repoDid || knot.repos != 1 {
		t.Fatalf("status=%s repo=%q error=%q, knot holds %d repos", got.Status, got.RepoDid, valueOrEmpty(got.Error), knot.repos)
	}
}
