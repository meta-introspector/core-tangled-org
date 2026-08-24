package knotacl

import (
	"context"
	"errors"
	"path/filepath"
	"slices"
	"sync"
	"testing"
	"time"

	"tangled.org/core/appview/db"
)

var rosterTestBase = time.Unix(1700000000, 0)

const rosterTTL = 5 * time.Minute

type fakeLister struct {
	mu          sync.Mutex
	memberCalls int
	members     []string
	err         error
	started     chan struct{}
	block       chan struct{}
}

func (f *fakeLister) GetKnotMembers(ctx context.Context, host string) ([]string, error) {
	f.mu.Lock()
	f.memberCalls++
	members, err, started, block := f.members, f.err, f.started, f.block
	f.mu.Unlock()
	if started != nil {
		close(started)
	}
	if block != nil {
		<-block
	}
	if err != nil {
		return nil, err
	}
	return members, nil
}

func (f *fakeLister) GetRepoCollaborators(ctx context.Context, host, repoDid string) ([]string, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.members, f.err
}

func (f *fakeLister) calls() int {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.memberCalls
}

func (f *fakeLister) set(members []string, err error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.members, f.err = members, err
}

func (f *fakeLister) arm(started, block chan struct{}) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.started, f.block = started, block
}

type fakeClock struct {
	mu sync.Mutex
	t  time.Time
}

func (c *fakeClock) now() time.Time {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.t
}

func (c *fakeClock) advance(d time.Duration) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.t = c.t.Add(d)
}

func rosterTestDB(t *testing.T) *db.DB {
	t.Helper()
	d, err := db.Make(context.Background(), filepath.Join(t.TempDir(), "appview.db"))
	if err != nil {
		t.Fatalf("db.Make: %v", err)
	}
	t.Cleanup(func() { d.Close() })
	return d
}

const rosterHost = "knot.nel.pet"

func TestRoster_BootstrapThenServesFromSqlite(t *testing.T) {
	clk := &fakeClock{t: rosterTestBase}
	f := &fakeLister{members: []string{"did:plc:boltless"}}
	r := newRoster(rosterTestDB(t), f, rosterTTL, clk.now, nil)
	ctx := context.Background()

	got, err := r.GetKnotMembers(ctx, rosterHost)
	if err != nil {
		t.Fatal(err)
	}
	if !slices.Equal(got, []string{"did:plc:boltless"}) {
		t.Errorf("bootstrap read = %v, want the drained roster", got)
	}

	if _, err := r.GetKnotMembers(ctx, rosterHost); err != nil {
		t.Fatal(err)
	}
	if f.calls() != 1 {
		t.Errorf("memberCalls=%d, want 1; a read within the reconcile TTL must be served from sqlite", f.calls())
	}

	clk.advance(rosterTTL)
	if _, err := r.GetKnotMembers(ctx, rosterHost); err != nil {
		t.Fatal(err)
	}
	if f.calls() != 2 {
		t.Errorf("memberCalls=%d, want 2; a stale scope must reconcile from XRPC", f.calls())
	}
}

func TestRoster_ColdUnreachableErrors(t *testing.T) {
	clk := &fakeClock{t: rosterTestBase}
	f := &fakeLister{err: errors.New("knot unreachable")}
	r := newRoster(rosterTestDB(t), f, rosterTTL, clk.now, nil)

	if _, err := r.GetKnotMembers(context.Background(), rosterHost); !errors.Is(err, ErrKnotUnreachable) {
		t.Fatalf("err=%v, want ErrKnotUnreachable when cold and the bootstrap drain fails", err)
	}
}

func TestRoster_StaleServedWhenUnreachable(t *testing.T) {
	clk := &fakeClock{t: rosterTestBase}
	f := &fakeLister{members: []string{"did:plc:boltless"}}
	r := newRoster(rosterTestDB(t), f, rosterTTL, clk.now, nil)
	ctx := context.Background()

	if _, err := r.GetKnotMembers(ctx, rosterHost); err != nil {
		t.Fatal(err)
	}

	clk.advance(2 * rosterTTL)
	f.set(nil, errors.New("knot unreachable"))

	got, err := r.GetKnotMembers(ctx, rosterHost)
	if err != nil {
		t.Fatalf("err=%v, want stale rows served when a once-synced scope goes unreachable", err)
	}
	if !slices.Equal(got, []string{"did:plc:boltless"}) {
		t.Errorf("stale read = %v, want the last good roster", got)
	}
}

func TestRoster_InvalidateForcesReconcile(t *testing.T) {
	clk := &fakeClock{t: rosterTestBase}
	f := &fakeLister{members: []string{"did:plc:boltless"}}
	r := newRoster(rosterTestDB(t), f, rosterTTL, clk.now, nil)
	ctx := context.Background()

	if _, err := r.GetKnotMembers(ctx, rosterHost); err != nil {
		t.Fatal(err)
	}
	r.InvalidateMembers(rosterHost)

	f.set([]string{"did:plc:akshay"}, nil)
	got, err := r.GetKnotMembers(ctx, rosterHost)
	if err != nil {
		t.Fatal(err)
	}
	if !slices.Equal(got, []string{"did:plc:akshay"}) {
		t.Errorf("post-invalidate read = %v, want a fresh reconcile within the TTL", got)
	}
	if f.calls() != 2 {
		t.Errorf("memberCalls=%d, want 2; invalidation must force the next read to reconcile", f.calls())
	}
}

func TestRoster_SingleflightCollapsesConcurrentColdReads(t *testing.T) {
	clk := &fakeClock{t: rosterTestBase}
	started := make(chan struct{})
	release := make(chan struct{})
	f := &fakeLister{members: []string{"did:plc:boltless"}, started: started, block: release}
	r := newRoster(rosterTestDB(t), f, rosterTTL, clk.now, nil)
	ctx := context.Background()

	var wg sync.WaitGroup
	call := func() {
		wg.Add(1)
		go func() {
			defer wg.Done()
			if _, err := r.GetKnotMembers(ctx, rosterHost); err != nil {
				t.Errorf("GetKnotMembers: %v", err)
			}
		}()
	}

	call()
	<-started
	for range make([]struct{}, 8) {
		call()
	}
	time.Sleep(20 * time.Millisecond)
	close(release)
	wg.Wait()

	if f.calls() != 1 {
		t.Errorf("memberCalls=%d, want 1; concurrent cold reads must collapse into a single reconcile", f.calls())
	}
}

func TestRoster_BackoffSuppressesRepeatedDrains(t *testing.T) {
	clk := &fakeClock{t: rosterTestBase}
	f := &fakeLister{members: []string{"did:plc:boltless"}}
	r := newRoster(rosterTestDB(t), f, rosterTTL, clk.now, nil)
	ctx := context.Background()

	if _, err := r.GetKnotMembers(ctx, rosterHost); err != nil {
		t.Fatal(err)
	}
	if f.calls() != 1 {
		t.Fatalf("memberCalls=%d, want 1 after bootstrap", f.calls())
	}

	clk.advance(rosterTTL)
	f.set(nil, errors.New("knot unreachable"))

	if got, err := r.GetKnotMembers(ctx, rosterHost); err != nil || !slices.Equal(got, []string{"did:plc:boltless"}) {
		t.Fatalf("got %v err %v, want the stale roster served", got, err)
	}
	if f.calls() != 2 {
		t.Fatalf("memberCalls=%d, want 2 after the first stale drain", f.calls())
	}

	if got, err := r.GetKnotMembers(ctx, rosterHost); err != nil || !slices.Equal(got, []string{"did:plc:boltless"}) {
		t.Fatalf("got %v err %v, want the stale roster served", got, err)
	}
	if f.calls() != 2 {
		t.Errorf("memberCalls=%d, want 2; a down knot must not be re-probed within the backoff window", f.calls())
	}

	clk.advance(reconcileBackoff)
	if _, err := r.GetKnotMembers(ctx, rosterHost); err != nil {
		t.Fatal(err)
	}
	if f.calls() != 3 {
		t.Errorf("memberCalls=%d, want 3; the probe must resume once the backoff window elapses", f.calls())
	}
}

func TestRoster_BackoffStillErrorsWhenCold(t *testing.T) {
	clk := &fakeClock{t: rosterTestBase}
	f := &fakeLister{err: errors.New("knot unreachable")}
	r := newRoster(rosterTestDB(t), f, rosterTTL, clk.now, nil)
	ctx := context.Background()

	if _, err := r.GetKnotMembers(ctx, rosterHost); !errors.Is(err, ErrKnotUnreachable) {
		t.Fatalf("err=%v, want ErrKnotUnreachable on the cold drain failure", err)
	}
	if f.calls() != 1 {
		t.Fatalf("memberCalls=%d, want 1", f.calls())
	}

	if _, err := r.GetKnotMembers(ctx, rosterHost); !errors.Is(err, ErrKnotUnreachable) {
		t.Fatalf("err=%v, want ErrKnotUnreachable during backoff for a cold scope", err)
	}
	if f.calls() != 1 {
		t.Errorf("memberCalls=%d, want 1; a cold scope must not be re-probed within the backoff window", f.calls())
	}
}
