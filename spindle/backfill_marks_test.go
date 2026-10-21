package spindle

import (
	"context"
	"log/slog"
	"testing"
)

func TestBackfilledRecordsOnlyMarkTheirRepo(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo")
	b := newBackfill(env.s, slog.Default(), shortTempDir(t))

	evt := markEvent(testRepoDid, env.spindleDid(), testOwner)
	evt.Record.Live = false
	if err := b.handle(context.Background(), evt); err != nil {
		t.Fatal(err)
	}
	if got := env.knot.count(); got != 0 {
		t.Fatalf("a backfilled manifest cost %d knot requests", got)
	}
	if _, marked, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || !marked {
		t.Fatalf("no mark for the backfilled repo, exists %v, %v", marked, err)
	}
}

func TestACatchUpMarksServedReposInsteadOfRefreshingThemOneByOne(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo")
	env.ensure(t)
	b := newBackfill(env.s, slog.Default(), shortTempDir(t))
	before := env.knot.count()

	if err := b.refresh(context.Background(), testRepoDid); err != nil {
		t.Fatal(err)
	}
	if got := env.knot.count(); got != before {
		t.Fatalf("the catch-up's refresh cost %d knot requests, it should leave that to the repo's job", got-before)
	}
	if _, marked, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || !marked {
		t.Fatalf("the served repo wasn't marked, exists %v, %v", marked, err)
	}
}
