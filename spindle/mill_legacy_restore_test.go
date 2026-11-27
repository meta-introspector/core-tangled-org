package spindle

import (
	"log/slog"
	"path/filepath"
	"testing"
	"time"

	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/mill"
	"tangled.org/core/spindle/models"
)

func TestRestorePreservesAnActiveLegacyPublicLease(t *testing.T) {
	ctx := t.Context()
	e := newEnsureEnv(t)
	e.serve("repo")
	path := filepath.Join(t.TempDir(), "legacy.db")
	old, err := db.Make(ctx, path)
	if err != nil {
		t.Fatal(err)
	}
	defer old.Close()
	if err := old.AddRepo(db.Repo{RepoDid: testRepoDid, Owner: testOwner, Knot: e.k.Host, Rkey: "repo"}); err != nil {
		t.Fatal(err)
	}
	id := models.PipelineId("legacy-run")
	if err := old.CreatePipeline(&models.PipelineRecord{ID: id, RepoDID: testRepoDid.String()}); err != nil {
		t.Fatal(err)
	}
	lease := db.MillLease{LeaseID: "legacy-lease", NodeID: "executor", Epoch: "epoch", Engine: "dummy", PipelineID: id.String(), Workflow: "build", State: "running", RepoDID: testRepoDid.String(), OwnerDID: testOwner.String()}
	if err := old.SaveMillLease(lease); err != nil {
		t.Fatal(err)
	}
	if _, err := old.Exec(`alter table repos drop column confirmed_public; delete from migrations where name = 'confirmed-public-enrollment'`); err != nil {
		t.Fatal(err)
	}
	if err := old.Close(); err != nil {
		t.Fatal(err)
	}
	e.s.db, err = db.Make(ctx, path)
	if err != nil {
		t.Fatal(err)
	}
	defer e.s.db.Close()
	if _, err := e.s.db.PublicRepo(ctx, testRepoDid); err == nil {
		t.Fatal("legacy enrollment was already confirmed")
	}
	m := mill.New(slog.New(slog.DiscardHandler), mill.Config{ReconnectGrace: time.Minute})
	m.Attach(e.s.db, e.s.n, nil)
	m.SetRunResumePolicy(e.s.repoAccess().MayResumeRun)
	if err := m.RestoreState(); err != nil {
		t.Fatal(err)
	}
	leases, err := e.s.db.ListMillLeases()
	if err != nil || len(leases) != 1 || leases[0].LeaseID != lease.LeaseID {
		t.Fatalf("restored leases: %+v, %v; want the active public lease", leases, err)
	}
}
