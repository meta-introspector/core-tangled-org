package db

import (
	"context"
	"path/filepath"
	"slices"
	"testing"

	"tangled.org/core/spindle/quota"
)

func TestReleasedNarsFreeTheirQuotaAgain(t *testing.T) {
	ctx := context.Background()
	database, err := Make(ctx, filepath.Join(t.TempDir(), "spindle.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { database.Close() })
	qs := NewQuotaStore(database, quota.Defaults{
		quota.ScopeRepo: quota.Resources{quota.ResourceCacheStorageBytes: 100},
	})
	identity := quota.Identity{OwnerDID: "did:web:alice", RepoDID: "did:web:alice/repo"}
	reserve := func(key string, amount int64) quota.Reservation {
		t.Helper()
		res, err := qs.Reserve(ctx, quota.ReserveRequest{
			Kind:      quota.KindNixCache,
			Key:       key,
			Identity:  identity,
			Resources: quota.Resources{quota.ResourceCacheStorageBytes: amount},
		})
		if err != nil {
			t.Fatal(err)
		}
		return res
	}
	first := reserve("nar/a.nar.xz", 80)
	if err := qs.BeginCommit(ctx, first.ID); err != nil {
		t.Fatal(err)
	}
	if err := qs.Commit(ctx, first.ID); err != nil {
		t.Fatal(err)
	}
	if res := reserve("nar/b.nar.xz", 50); res.Allowed {
		t.Fatal("a 50 byte nar fit next to 80 of a 100 byte limit")
	}

	released, bytes, unmatched, err := qs.ReleaseNixObjects(ctx, []string{"nar/a.nar.xz", "nar/gone.nar.xz"})
	if err != nil {
		t.Fatal(err)
	}
	if released != 1 || bytes != 80 || !slices.Equal(unmatched, []string{"nar/gone.nar.xz"}) {
		t.Fatalf("released %d allocations, %d bytes, unmatched %v, want 1, 80 and the unknown one", released, bytes, unmatched)
	}
	if res := reserve("nar/b.nar.xz", 50); !res.Allowed {
		t.Fatalf("the nar still doesn't fit after the release: %+v", res)
	}

	released, bytes, unmatched, err = qs.ReleaseNixObjects(ctx, []string{"nar/a.nar.xz"})
	if err != nil || released != 0 || bytes != 0 || len(unmatched) != 1 {
		t.Fatalf("second release = %d, %d, %v, %v, want nothing released", released, bytes, unmatched, err)
	}
}
