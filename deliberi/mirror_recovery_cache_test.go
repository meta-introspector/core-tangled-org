package deliberi

import (
	"context"
	"errors"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
)

func TestRepoGoneRefreshesCachedMissAfterRecovery(t *testing.T) {
	ctx := context.Background()
	upstream := &failingDirectory{MockDirectory: identity.NewMockDirectory(), err: identity.ErrDIDNotFound}
	cached := identity.NewCacheDirectory(upstream, 10, time.Hour, time.Hour, time.Hour)
	if _, err := cached.LookupDID(ctx, testSpace); !errors.Is(err, identity.ErrDIDNotFound) {
		t.Fatalf("initial miss = %v, want not found", err)
	}

	upstream.MockDirectory.Insert(identity.Identity{DID: testSpace})
	upstream.err = nil
	if _, hit, err := cached.LookupDIDWithCacheState(ctx, testSpace); !hit || !errors.Is(err, identity.ErrDIDNotFound) {
		t.Fatalf("after recovery: cache hit = %v, err = %v, want cached miss", hit, err)
	}

	client := &mirrorClient{dir: cached}
	if gone, err := client.RepoGone(ctx, testSpace); gone || err != nil {
		t.Fatalf("after recovery: RepoGone = %v, %v; want live", gone, err)
	}
	if ident, hit, err := cached.LookupDIDWithCacheState(ctx, testSpace); !hit || err != nil || ident == nil || ident.DID != testSpace {
		t.Fatalf("after RepoGone: cache hit = %v, identity = %v, err = %v; want recovered DID", hit, ident, err)
	}
}
