package quota

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"log/slog"
	"maps"
	"slices"
	"strings"
	"time"
)

type CacheEntry struct {
	Key               string
	RepoDID, OwnerDID string
	Size              int64
	LastUsed          time.Time
	// Evict skips an entry whose version moved since it was listed
	Version int64
}

type Subject struct {
	Scope Scope
	DID   string
}

// CacheKind is a cache whose entries are charged to cache_storage_bytes
type CacheKind interface {
	// least recently used first, leaving out what the kind can't drop yet
	Evictable(ctx context.Context, s Subject, limit int) ([]CacheEntry, error)
	// returns what went, and its quota allocation went with it
	Evict(ctx context.Context, entries []CacheEntry) ([]CacheEntry, error)
}

type Limits interface {
	LimitFor(ctx context.Context, scope Scope, did, resource string) (*int64, error)
}

type UsageLister interface {
	ListUsage(ctx context.Context) ([]Usage, error)
}

const evictBatch = 1000

// Evictor trims repos and users back under their cache limits, oldest first across every kind
type Evictor struct {
	Usage  UsageLister
	Limits Limits
	Kinds  []CacheKind
	Log    *slog.Logger
}

func (e *Evictor) Start(ctx context.Context, interval time.Duration) {
	if interval <= 0 || len(e.Kinds) == 0 {
		return
	}
	go func() {
		e.evictUntilIdle(ctx)
		ticker := time.NewTicker(interval)
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-ticker.C:
				e.evictUntilIdle(ctx)
			}
		}
	}()
}

// a kind can free more once a pass removed what pinned it, like a nix path's last referrer
func (e *Evictor) evictUntilIdle(ctx context.Context) {
	total := 0
	for {
		n, err := e.Evict(ctx)
		total += n
		if err != nil {
			e.Log.Warn("cache eviction failed", "evicted", total, "err", err)
		}
		if n == 0 {
			if err == nil && total > 0 {
				e.Log.Info("evicted cache entries over their quota", "count", total)
			}
			return
		}
	}
}

// Evict runs one pass and keeps going past a subject that fails
func (e *Evictor) Evict(ctx context.Context) (int, error) {
	usages, err := e.Usage.ListUsage(ctx)
	if err != nil {
		return 0, err
	}
	used := map[Scope]map[string]int64{ScopeRepo: {}, ScopeUser: {}}
	for _, u := range usages {
		if u.Resource == ResourceCacheStorageBytes && used[u.Scope] != nil {
			used[u.Scope][u.DID] = u.Used
		}
	}

	evicted := 0
	var errs []error
	for _, scope := range []Scope{ScopeRepo, ScopeUser} {
		for _, did := range slices.Sorted(maps.Keys(used[scope])) {
			limit, err := e.Limits.LimitFor(ctx, scope, did, ResourceCacheStorageBytes)
			if err != nil {
				errs = append(errs, fmt.Errorf("resolving the cache storage limit of %s: %w", did, err))
				continue
			}
			if limit == nil || used[scope][did] <= *limit {
				continue
			}
			gone, err := e.evictFrom(ctx, Subject{Scope: scope, DID: did}, used[scope][did]-*limit)
			if err != nil {
				errs = append(errs, err)
			}
			evicted += len(gone)
			for _, entry := range gone {
				used[ScopeRepo][entry.RepoDID] -= entry.Size
				used[ScopeUser][entry.OwnerDID] -= entry.Size
			}
		}
	}
	return evicted, errors.Join(errs...)
}

func (e *Evictor) evictFrom(ctx context.Context, s Subject, need int64) ([]CacheEntry, error) {
	type candidate struct {
		kind  int
		entry CacheEntry
	}
	var candidates []candidate
	for i, kind := range e.Kinds {
		entries, err := kind.Evictable(ctx, s, evictBatch)
		if err != nil {
			return nil, fmt.Errorf("listing the cache entries %s could lose: %w", s.DID, err)
		}
		for _, entry := range entries {
			candidates = append(candidates, candidate{i, entry})
		}
	}
	slices.SortStableFunc(candidates, func(a, b candidate) int {
		return cmp.Or(a.entry.LastUsed.Compare(b.entry.LastUsed), strings.Compare(a.entry.Key, b.entry.Key))
	})

	picked := make([][]CacheEntry, len(e.Kinds))
	for _, c := range candidates {
		if need <= 0 {
			break
		}
		picked[c.kind] = append(picked[c.kind], c.entry)
		need -= c.entry.Size
	}
	var gone []CacheEntry
	var errs []error
	for i, entries := range picked {
		if len(entries) == 0 {
			continue
		}
		evicted, err := e.Kinds[i].Evict(ctx, entries)
		if err != nil {
			errs = append(errs, fmt.Errorf("evicting from %s: %w", s.DID, err))
		}
		gone = append(gone, evicted...)
	}
	return gone, errors.Join(errs...)
}
