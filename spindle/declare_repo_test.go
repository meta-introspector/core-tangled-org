package spindle

import (
	"context"
	"errors"
	"testing"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/xrpc"
)

func (e *ensureEnv) privateManifest(spindle string) {
	m := manifestRecord(testOwner, "secret", spindle)
	private := "private"
	m.Visibility = &private
	e.knot.put(testRepoDid, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, m)
}

func TestAPrivateRepoIsServedOnlyOnceItsOwnerDeclaredIt(t *testing.T) {
	env := newEnsureEnv(t)
	env.privateManifest(env.spindleDid())
	// a pds declaration is public, it doesn't count for a private repo
	env.knot.declare(testOwner, "secret", testRepoDid)
	if env.ensure(t) != nil {
		t.Fatal("served a private repo its owner never declared to us")
	}

	ctx := context.Background()
	if err := env.s.DeclareRepo(ctx, testNewOwner, testRepoDid); !errors.Is(err, knotclient.ErrNotFound) {
		t.Fatalf("someone else declaring = %v, want the repo to look missing", err)
	}
	env.wantNoRows(t)

	if err := env.s.DeclareRepo(ctx, testOwner, testRepoDid); err != nil {
		t.Fatal(err)
	}
	if rows := env.rows(t); len(rows) != 1 || rows[0].Owner != testOwner {
		t.Fatalf("rows = %+v, want the declared repo served", rows)
	}
}

func TestDeclaringARepoForAnotherSpindleStoresNothing(t *testing.T) {
	env := newEnsureEnv(t)
	env.privateManifest("did:web:other.spindle.example")
	if err := env.s.DeclareRepo(context.Background(), testOwner, testRepoDid); !errors.Is(err, xrpc.ErrOtherSpindle) {
		t.Fatalf("declare = %v, want ErrOtherSpindle", err)
	}
	if declarer, err := env.s.db.RepoDeclarer(testRepoDid); err != nil || declarer != "" {
		t.Fatalf("declarer = %q (%v), want none", declarer, err)
	}
}

func TestMovingAPrivateRepoAwayDropsItsDeclaration(t *testing.T) {
	env := newEnsureEnv(t)
	env.privateManifest(env.spindleDid())
	if err := env.s.DeclareRepo(context.Background(), testOwner, testRepoDid); err != nil {
		t.Fatal(err)
	}

	env.privateManifest("did:web:other.spindle.example")
	env.ensure(t)
	env.wantNoRows(t)

	env.privateManifest(env.spindleDid())
	if env.ensure(t) != nil {
		t.Fatal("moving back served the repo on the old declaration, want a new one")
	}
}

func TestEnsureRepoRemembersAPrivateManifestEvenWhenItServesNothing(t *testing.T) {
	env := newEnsureEnv(t)
	env.privateManifest("did:web:other.spindle.example")
	if env.ensure(t) != nil {
		t.Fatal("served a repo whose manifest names another spindle")
	}
	if private, err := env.s.db.IsRepoPrivate(testRepoDid); err != nil || !private {
		t.Fatalf("private = %v, %v, want old runs kept closed", private, err)
	}

	env.serve("repo")
	if env.ensure(t) == nil {
		t.Fatal("didn't serve the repo once it went public")
	}
	if private, err := env.s.db.IsRepoPrivate(testRepoDid); err != nil || private {
		t.Fatalf("private = %v, %v after the repo went public", private, err)
	}
}
