package nixcache

import (
	"context"
	"database/sql"
	"errors"
	"io"
	"log/slog"
	"net/http"
	"path/filepath"
	"testing"
	"time"

	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/quota"
)

type realStack struct {
	t      *testing.T
	db     *sql.DB
	qs     *db.QuotaStore
	client *Client
	issuer *Issuer
	grant  string
	pull   string
	cache  string
	id     quota.Identity
}

func newRealStack(t *testing.T) *realStack {
	t.Helper()
	client, key := startAtticd(t)
	database, err := db.Make(context.Background(), filepath.Join(t.TempDir(), "spindle.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { database.Close() })
	issuer := &Issuer{Client: *client, Key: key}
	grant, err := issuer.Grant(context.Background(), repoA, ownerX, "test", true, time.Now().Add(time.Hour))
	if err != nil {
		t.Fatal(err)
	}
	return &realStack{
		t:      t,
		db:     database.DB,
		qs:     db.NewQuotaStore(database, quota.Defaults{}),
		client: client,
		issuer: issuer,
		grant:  grant.PushToken,
		pull:   grant.PullToken,
		cache:  grant.Cache,
		id:     quota.Identity{OwnerDID: ownerX, RepoDID: repoA},
	}
}

func (s *realStack) push(hash, name, contents string, references ...string) NarInfo {
	s.t.Helper()
	info := uploadTestPath(s.t, s.client, s.grant, s.cache, hash, name, contents, references...)
	s.commit(info)
	return info
}

func (s *realStack) commit(info NarInfo) {
	s.t.Helper()
	ctx := context.Background()
	res, err := s.qs.Reserve(ctx, quota.ReserveRequest{
		Kind:      quota.KindNixCache,
		Key:       quota.NixCacheKey(s.cache, info.StorePathHash),
		Identity:  s.id,
		Resources: quota.Resources{quota.ResourceCacheStorageBytes: info.NarSize},
		NixObject: &quota.NixObject{Cache: s.cache, StoreHash: info.StorePathHash, StorePath: info.StorePath, NarSize: info.NarSize, References: info.References},
	})
	if err != nil || !res.Allowed {
		s.t.Fatalf("Reserve = %+v, %v", res, err)
	}
	if err := s.qs.BeginCommit(ctx, res.ID); err != nil {
		s.t.Fatal(err)
	}
	if err := s.qs.Commit(ctx, res.ID); err != nil {
		s.t.Fatal(err)
	}
}

func (s *realStack) limit(bytes int64) {
	s.t.Helper()
	if err := s.qs.SetLimit(context.Background(), repoA, quota.ResourceCacheStorageBytes, bytes); err != nil {
		s.t.Fatal(err)
	}
}

// the clock runs an hour ahead, so fresh pushes already count as past grace
func (s *realStack) pruner(index Index) *Pruner {
	return &Pruner{
		Index: index,
		Attic: s.issuer,
		Grace: 30 * time.Minute,
		Log:   slog.New(slog.NewTextHandler(io.Discard, nil)),
		now:   func() time.Time { return time.Now().Add(time.Hour) },
	}
}

// one tick: the pruner's own pass, then the quota evictor's
func (s *realStack) pass(pruner *Pruner) (int, error) {
	ctx := context.Background()
	n, err := pruner.Prune(ctx)
	evictor := &quota.Evictor{Usage: s.qs, Limits: s.qs, Kinds: []quota.CacheKind{pruner}}
	m, evictErr := evictor.Evict(ctx)
	return n + m, errors.Join(err, evictErr)
}

func (s *realStack) narinfoStatus(hash string) int {
	s.t.Helper()
	req, err := http.NewRequest(http.MethodGet, s.client.BaseURL+"/"+s.cache+"/"+hash+".narinfo", nil)
	if err != nil {
		s.t.Fatal(err)
	}
	req.Header.Set("Authorization", "Bearer "+s.pull)
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		s.t.Fatal(err)
	}
	resp.Body.Close()
	return resp.StatusCode
}

func (s *realStack) charged() (allocated, indexed int64) {
	s.t.Helper()
	usages, err := s.qs.ListUsage(context.Background())
	if err != nil {
		s.t.Fatal(err)
	}
	for _, u := range usages {
		if u.Scope == quota.ScopeRepo && u.DID == repoA && u.Resource == quota.ResourceCacheStorageBytes {
			allocated = u.Used
		}
	}
	byRepo, _, _, err := s.qs.NixCacheUsage(context.Background())
	if err != nil {
		s.t.Fatal(err)
	}
	return allocated, byRepo[repoA]
}

func (s *realStack) live() []string {
	s.t.Helper()
	rows, err := s.db.Query(`SELECT store_hash FROM nix_objects WHERE cache = ? AND state = 'live' ORDER BY store_hash`, s.cache)
	if err != nil {
		s.t.Fatal(err)
	}
	defer rows.Close()
	var hashes []string
	for rows.Next() {
		var h string
		if err := rows.Scan(&h); err != nil {
			s.t.Fatal(err)
		}
		hashes = append(hashes, h)
	}
	return hashes
}

func (s *realStack) wantCharged(want int64) {
	s.t.Helper()
	if allocated, indexed := s.charged(); allocated != want || indexed != want {
		s.t.Errorf("repo charged %d by allocations and %d by the index, want %d", allocated, indexed, want)
	}
}

func TestAtticdPruneAgainstTheRealIndex(t *testing.T) {
	s := newRealStack(t)
	app, lib := hash('a'), hash('b')
	libInfo := s.push(lib, "lib", "library")
	appInfo := s.push(app, "app", "a program that is longer than its library", lib+"-lib")
	s.limit(appInfo.NarSize)
	pruner := s.pruner(s.qs)

	if n, err := s.pass(pruner); err != nil || n != 1 {
		t.Fatalf("first pass = %d, %v; want the referrer evicted", n, err)
	}
	if s.narinfoStatus(app) != http.StatusNotFound || s.narinfoStatus(lib) != http.StatusOK {
		t.Errorf("after the first pass app is %d and lib %d, want 404 and 200", s.narinfoStatus(app), s.narinfoStatus(lib))
	}
	if got := s.live(); len(got) != 1 || got[0] != lib {
		t.Errorf("index holds %v, want only lib", got)
	}
	s.wantCharged(libInfo.NarSize)

	if n, err := s.pass(pruner); err != nil || n != 0 {
		t.Fatalf("a pass under the limit = %d, %v; want nothing", n, err)
	}

	s.limit(1)
	if n, err := s.pass(pruner); err != nil || n != 1 {
		t.Fatalf("pass after the limit dropped = %d, %v; want the dependency evicted", n, err)
	}
	if s.narinfoStatus(lib) != http.StatusNotFound {
		t.Error("lib is still served after its eviction")
	}
	s.wantCharged(0)
}

// pushes again right after the mark, before the delete
type uploadsAfterMark struct {
	*db.QuotaStore
	reupload func()
}

func (u uploadsAfterMark) MarkNixEvicting(ctx context.Context, rows []db.NixObjectRow, usedBefore time.Time) ([]db.NixObjectRow, error) {
	marked, err := u.QuotaStore.MarkNixEvicting(ctx, rows, usedBefore)
	u.reupload()
	return marked, err
}

func TestAtticdPruneKeepsAPathUploadedBetweenMarkAndFinish(t *testing.T) {
	s := newRealStack(t)
	ctx := context.Background()
	path := hash('a')
	info := s.push(path, "again", "contents")
	index := uploadsAfterMark{QuotaStore: s.qs, reupload: func() {
		info = uploadTestPath(t, s.client, s.grant, s.cache, path, "again", "contents")
		s.commit(info)
	}}
	pruner := s.pruner(index)
	pruner.Retention = time.Minute

	if _, err := pruner.Prune(ctx); err != nil {
		t.Fatal(err)
	}
	if got := s.live(); len(got) != 1 || got[0] != path {
		t.Fatalf("index holds %v after the pass, want the re-uploaded path still live", got)
	}
	s.wantCharged(info.NarSize)

	if s.narinfoStatus(path) != http.StatusNotFound {
		t.Fatal("the delete call left the path in attic")
	}

	s.push(path, "again", "contents")
	if s.narinfoStatus(path) != http.StatusOK {
		t.Error("uploading the path again didn't put it back in attic")
	}
	if got := s.live(); len(got) != 1 || got[0] != path {
		t.Errorf("index holds %v after the re-upload, want the path live", got)
	}
	s.wantCharged(info.NarSize)
}
