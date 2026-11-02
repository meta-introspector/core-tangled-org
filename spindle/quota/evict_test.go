package quota_test

import (
	"context"
	"errors"
	"slices"
	"testing"
	"time"

	"tangled.org/core/spindle/quota"
)

var evictNow = time.Date(2026, 11, 3, 12, 0, 0, 0, time.UTC)

type fakeKind struct {
	entries map[string]quota.CacheEntry
	pinned  map[string]bool
	evicted []string
	fail    error
}

func newFakeKind(entries ...quota.CacheEntry) *fakeKind {
	k := &fakeKind{entries: map[string]quota.CacheEntry{}, pinned: map[string]bool{}}
	for _, e := range entries {
		k.entries[e.Key] = e
	}
	return k
}

func (k *fakeKind) Evictable(_ context.Context, s quota.Subject, limit int) ([]quota.CacheEntry, error) {
	var out []quota.CacheEntry
	for _, e := range k.entries {
		if k.pinned[e.Key] || s.Scope == quota.ScopeRepo && e.RepoDID != s.DID || s.Scope == quota.ScopeUser && e.OwnerDID != s.DID {
			continue
		}
		out = append(out, e)
	}
	slices.SortFunc(out, func(a, b quota.CacheEntry) int { return a.LastUsed.Compare(b.LastUsed) })
	return out[:min(limit, len(out))], nil
}

func (k *fakeKind) Evict(_ context.Context, entries []quota.CacheEntry) ([]quota.CacheEntry, error) {
	if k.fail != nil {
		return nil, k.fail
	}
	for _, e := range entries {
		delete(k.entries, e.Key)
		k.evicted = append(k.evicted, e.Key)
	}
	return entries, nil
}

type kindUsage []*fakeKind

func (u kindUsage) ListUsage(context.Context) ([]quota.Usage, error) {
	used := map[quota.Subject]int64{}
	for _, k := range u {
		for _, e := range k.entries {
			used[quota.Subject{Scope: quota.ScopeRepo, DID: e.RepoDID}] += e.Size
			used[quota.Subject{Scope: quota.ScopeUser, DID: e.OwnerDID}] += e.Size
		}
	}
	var out []quota.Usage
	for s, n := range used {
		out = append(out, quota.Usage{Scope: s.Scope, DID: s.DID, Resource: quota.ResourceCacheStorageBytes, Used: n})
	}
	return out, nil
}

type limits map[string]int64

func (l limits) LimitFor(_ context.Context, _ quota.Scope, did, _ string) (*int64, error) {
	if v, ok := l[did]; ok {
		return &v, nil
	}
	return nil, nil
}

func entry(key, repo, owner string, size int64, ago time.Duration) quota.CacheEntry {
	return quota.CacheEntry{Key: key, RepoDID: repo, OwnerDID: owner, Size: size, LastUsed: evictNow.Add(-ago)}
}

func evictor(l limits, kinds ...*fakeKind) *quota.Evictor {
	e := &quota.Evictor{Usage: kindUsage(kinds), Limits: l}
	for _, k := range kinds {
		e.Kinds = append(e.Kinds, k)
	}
	return e
}

func TestEvictorTakesTheLeastRecentlyUsedAcrossKinds(t *testing.T) {
	nix := newFakeKind(
		entry("nix-old", "did:repo", "did:owner", 10, 5*time.Hour),
		entry("nix-new", "did:repo", "did:owner", 10, 1*time.Hour),
	)
	generic := newFakeKind(
		entry("generic-older", "did:repo", "did:owner", 10, 4*time.Hour),
		entry("generic-new", "did:repo", "did:owner", 10, 2*time.Hour),
	)

	n, err := evictor(limits{"did:repo": 20}, nix, generic).Evict(context.Background())
	if err != nil || n != 2 {
		t.Fatalf("Evict = %d, %v; want 2", n, err)
	}
	if !slices.Equal(nix.evicted, []string{"nix-old"}) || !slices.Equal(generic.evicted, []string{"generic-older"}) {
		t.Fatalf("evicted nix %v and generic %v, want the oldest of each", nix.evicted, generic.evicted)
	}
}

func TestEvictorCountsARepoEvictionAgainstItsOwner(t *testing.T) {
	kind := newFakeKind(
		entry("a", "did:repo-a", "did:owner", 10, 5*time.Hour),
		entry("b", "did:repo-a", "did:owner", 10, 4*time.Hour),
		entry("c", "did:repo-b", "did:owner", 10, 3*time.Hour),
	)

	if n, err := evictor(limits{"did:repo-a": 10, "did:owner": 20}, kind).Evict(context.Background()); err != nil || n != 1 {
		t.Fatalf("Evict = %d, %v; want 1, the repo's eviction already brings the owner under", n, err)
	}
	if !slices.Equal(kind.evicted, []string{"a"}) {
		t.Fatalf("evicted %v, want a", kind.evicted)
	}
}

func TestEvictorKeepsGoingPastAFailingKind(t *testing.T) {
	broken := newFakeKind(entry("x", "did:repo-a", "did:owner-a", 10, 5*time.Hour))
	broken.fail = errors.New("store down")
	fine := newFakeKind(
		entry("y", "did:repo-b", "did:owner-b", 10, 5*time.Hour),
		entry("z", "did:repo-b", "did:owner-b", 10, 4*time.Hour),
	)

	n, err := evictor(limits{"did:repo-a": 1, "did:repo-b": 10}, broken, fine).Evict(context.Background())
	if !errors.Is(err, broken.fail) || n != 1 {
		t.Fatalf("Evict = %d, %v; want 1 and the failing kind's error", n, err)
	}
	if !slices.Equal(fine.evicted, []string{"y"}) {
		t.Fatalf("evicted %v, want y", fine.evicted)
	}
}
