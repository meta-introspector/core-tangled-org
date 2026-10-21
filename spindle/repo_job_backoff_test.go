package spindle

import (
	"context"
	"testing"
)

func TestAKickedRepoStillWaitsOutItsBackoff(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo")
	env.ensure(t)
	if err := env.s.markRepo(testRepoDid); err != nil {
		t.Fatal(err)
	}
	env.knot.failing = true
	env.s.runRepoJob(context.Background(), testRepoDid)
	if attempts, marked, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || !marked || attempts != 1 {
		t.Fatalf("setup: attempts %d, exists %v, %v, want one failed refresh", attempts, marked, err)
	}
	before := env.knot.count()

	// a pull event or record mark kicks the repo while it is backing off
	env.s.runRepoJob(context.Background(), testRepoDid)
	if got := env.knot.count(); got != before {
		t.Fatalf("a repo that is backing off made %d knot requests when it was kicked", got-before)
	}
	if attempts, _, err := env.s.db.RepoRetryRow(testRepoDid); err != nil || attempts != 1 {
		t.Fatalf("attempts = %d, %v, want the backoff left at one failure", attempts, err)
	}

	// a new event is news, so it doesn't wait
	if err := env.s.markRepo(testRepoDid); err != nil {
		t.Fatal(err)
	}
	env.s.runRepoJob(context.Background(), testRepoDid)
	if env.knot.count() == before {
		t.Fatal("a fresh mark didn't make the repo refresh")
	}
}
