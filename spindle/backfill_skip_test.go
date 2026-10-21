package spindle

import (
	"context"
	"log/slog"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/tapc"
)

func TestBackfilledRecordsOfAServedRepoLeaveItsMarkToTheCatchUp(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo", testBob)
	env.ensure(t)
	b := newBackfill(env.s, slog.Default(), shortTempDir(t))
	before := env.knot.count()

	manifest := markEvent(testRepoDid, env.spindleDid(), testOwner)
	collaborator := recordEvent(testRepoDid, org_tangled.GraphCollaboratorNSID, testBob.String(), tapc.RecordCreateAction, map[string]string{})
	for _, evt := range []tapc.Event{manifest, collaborator} {
		evt.Record.Live = false
		if err := b.handle(context.Background(), evt); err != nil {
			t.Fatal(err)
		}
	}
	if _, marked, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || marked {
		t.Fatalf("a served repo's backfilled records marked it, exists %v, %v", marked, err)
	}
	if got := env.knot.count(); got != before {
		t.Fatalf("backfilled records cost %d knot requests", got-before)
	}

	declaration := recordEvent(testOwner, org_tangled.RepoDeclarationNSID, "repo", tapc.RecordCreateAction, org_tangled.RepoDeclaration{Repo: testRepoDid.String()})
	declaration.Record.Live = false
	if err := b.handle(context.Background(), declaration); err != nil {
		t.Fatal(err)
	}
	if _, marked, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || marked {
		t.Fatalf("a served repo's backfilled declaration marked it, exists %v, %v", marked, err)
	}
}

func TestABackfilledDeclarationOfARepoNotServedYetStillMarksIt(t *testing.T) {
	env := newEnsureEnv(t)
	b := newBackfill(env.s, slog.Default(), shortTempDir(t))

	declaration := recordEvent(testOwner, org_tangled.RepoDeclarationNSID, "repo", tapc.RecordCreateAction, org_tangled.RepoDeclaration{Repo: testRepoDid.String()})
	declaration.Record.Live = false
	if err := b.handle(context.Background(), declaration); err != nil {
		t.Fatal(err)
	}
	if _, marked, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || !marked {
		t.Fatalf("a new repo's backfilled declaration left no mark, exists %v, %v", marked, err)
	}
}

func TestABackfilledDeclarationThatNamesAnotherRepoStillMarksIt(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo", testBob)
	env.ensure(t)
	b := newBackfill(env.s, slog.Default(), shortTempDir(t))

	other := syntax.DID("did:plc:otherrepo")
	declaration := recordEvent(testOwner, org_tangled.RepoDeclarationNSID, "repo", tapc.RecordCreateAction, org_tangled.RepoDeclaration{Repo: other.String()})
	declaration.Record.Live = false
	if err := b.handle(context.Background(), declaration); err != nil {
		t.Fatal(err)
	}
	if _, marked, err := env.s.db.RepoRetryRow(other); err != nil || !marked {
		t.Fatalf("a backfilled declaration naming another repo left no mark, exists %v, %v", marked, err)
	}
}

func TestAServedRepoWhoseBackfillFailedIsMarkedAnyway(t *testing.T) {
	f := &fakeHydrant{}
	failOn(f, pendingRepo)
	b := catchUpBackfill(t, f)
	if err := b.CatchUp(); err != nil {
		t.Fatal(err)
	}

	runRound(t, b)

	if _, marked, err := b.s.db.RepoRetryRow(pendingRepo); err != nil || !marked {
		t.Fatalf("the served repo wasn't marked after its backfill failed, exists %v, %v", marked, err)
	}
	if got := pendingDids(t, b); len(got) == 0 {
		t.Fatal("the failed repo left the pending list, it has to stay for the next round")
	}
}
