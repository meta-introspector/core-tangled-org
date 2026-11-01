package nixcache

import (
	"context"
	"testing"
	"time"

	"tangled.org/core/spindle/quota"
)

// stops after BeginCommit, which is where a restart can land
func (s *realStack) interrupted(hash string, info NarInfo) string {
	s.t.Helper()
	ctx := context.Background()
	res, err := s.qs.Reserve(ctx, quota.ReserveRequest{
		Kind:      quota.KindNixCache,
		Key:       quota.NixCacheKey(s.cache, hash),
		Identity:  s.id,
		Resources: quota.Resources{quota.ResourceCacheStorageBytes: info.NarSize},
		NixObject: &quota.NixObject{Cache: s.cache, StoreHash: hash, StorePath: info.StorePath, NarSize: info.NarSize, References: info.References},
	})
	if err != nil || !res.Allowed {
		s.t.Fatalf("Reserve = %+v, %v", res, err)
	}
	if err := s.qs.BeginCommit(ctx, res.ID); err != nil {
		s.t.Fatal(err)
	}
	return res.ID
}

func TestAtticdRestartCommitsAnUploadThatReachedAttic(t *testing.T) {
	s := newRealStack(t)
	ctx := context.Background()
	path := hash('a')
	info := uploadTestPath(t, s.client, s.grant, s.cache, path, "landed", "contents")
	s.interrupted(path, info)

	publishing, err := s.qs.Recover(ctx, nil)
	if err != nil || len(publishing) != 1 {
		t.Fatalf("Recover = %+v, %v; want the interrupted upload back", publishing, err)
	}
	pruner := s.pruner(s.qs)
	pruner.Publishing, pruner.Reservations = publishing, s.qs
	pruner.Start(t.Context(), time.Hour)

	waitFor(t, "the first tick to index the upload", func() bool { return len(s.live()) == 1 })
	if got := s.live(); got[0] != path {
		t.Errorf("index holds %v, want %s", got, path)
	}
	s.wantCharged(info.NarSize)
	if s.narinfoStatus(path) != 200 {
		t.Error("the committed path isn't served")
	}
}

func TestAtticdRestartReleasesAnUploadThatNeverReachedAttic(t *testing.T) {
	s := newRealStack(t)
	ctx := context.Background()
	path := hash('a')
	s.interrupted(path, NarInfo{StorePathHash: path, StorePath: "/nix/store/" + path + "-lost", NarSize: 10})

	publishing, err := s.qs.Recover(ctx, nil)
	if err != nil || len(publishing) != 1 {
		t.Fatalf("Recover = %+v, %v; want the interrupted upload back", publishing, err)
	}
	pruner := s.pruner(s.qs)
	pruner.Publishing, pruner.Reservations = publishing, s.qs
	pruner.resolvePublishing(ctx)

	if len(pruner.Publishing) != 0 {
		t.Errorf("kept = %+v, want the released upload gone from the list", pruner.Publishing)
	}
	if got := s.live(); len(got) != 0 {
		t.Errorf("index holds %v, want nothing", got)
	}
	s.wantCharged(0)
	var held int
	if err := s.db.QueryRow(`SELECT count(*) FROM quota_reservations`).Scan(&held); err != nil || held != 0 {
		t.Errorf("%d reservations held, %v; want none", held, err)
	}
}

func TestAtticdRestartSettlesAReservationALiveRunAlreadyTook(t *testing.T) {
	s := newRealStack(t)
	ctx := context.Background()
	path := hash('a')
	info := uploadTestPath(t, s.client, s.grant, s.cache, path, "landed", "contents")
	id := s.interrupted(path, info)
	publishing, err := s.qs.Recover(ctx, nil)
	if err != nil || len(publishing) != 1 {
		t.Fatalf("Recover = %+v, %v", publishing, err)
	}
	if err := s.qs.Commit(ctx, id); err != nil {
		t.Fatal(err)
	}
	pruner := s.pruner(s.qs)
	pruner.Publishing, pruner.Reservations = publishing, s.qs

	pruner.resolvePublishing(ctx)

	if len(pruner.Publishing) != 0 {
		t.Errorf("kept = %+v, want the already committed upload resolved", pruner.Publishing)
	}
	s.wantCharged(info.NarSize)
}
