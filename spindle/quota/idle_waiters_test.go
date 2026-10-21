package quota_test

import (
	"context"
	"fmt"
	"path/filepath"
	"sync/atomic"
	"testing"
	"time"

	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/quota"
)

// each Reserve is a write tx, which makes counting them count the write locks
type countingStore struct {
	*db.QuotaStore
	reserves atomic.Int64
}

func (s *countingStore) Reserve(ctx context.Context, req quota.ReserveRequest) (quota.Reservation, error) {
	s.reserves.Add(1)
	return s.QuotaStore.Reserve(ctx, req)
}

func TestIdleWaitersDontTakeTheWriteLock(t *testing.T) {
	ctx := context.Background()
	d, err := db.Make(ctx, filepath.Join(t.TempDir(), "spindle.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { d.Close() })
	defaults := quota.Defaults{quota.ScopeUser: quota.Resources{quota.ResourceWorkflows: 1}}
	store := &countingStore{QuotaStore: db.NewQuotaStore(d, defaults)}
	mgr := quota.NewManager(store, 20*time.Millisecond, nil)
	t.Cleanup(mgr.Close)

	req := func(owner int, key string) quota.ReserveRequest {
		return quota.ReserveRequest{
			ID:        fmt.Sprintf("%s-%d", key, owner),
			Kind:      quota.KindWorkflow,
			Key:       fmt.Sprintf("%s-%d", key, owner),
			Identity:  quota.Identity{OwnerDID: fmt.Sprintf("did:plc:owner%d", owner), RepoDID: fmt.Sprintf("did:plc:repo%d", owner)},
			Resources: quota.Resources{quota.ResourceWorkflows: 1},
		}
	}

	const owners = 10
	leases := make([]quota.Lease, owners)
	waiters := make([]chan quota.Lease, owners)
	waitCtx, cancelWaiters := context.WithCancel(ctx)
	t.Cleanup(cancelWaiters)
	for i := range owners {
		lease, err := mgr.Acquire(ctx, req(i, "first"))
		if err != nil {
			t.Fatal(err)
		}
		leases[i] = lease
		waiters[i] = make(chan quota.Lease, 1)
		go func() {
			l, err := mgr.Acquire(waitCtx, req(i, "second"))
			if err != nil {
				if waitCtx.Err() == nil {
					t.Error(err)
				}
				return
			}
			waiters[i] <- l
		}()
	}
	time.Sleep(300 * time.Millisecond)

	before := store.reserves.Load()
	time.Sleep(time.Second)
	if got := store.reserves.Load() - before; got > 2 {
		t.Fatalf("%d Reserve write txs in 1s for %d idle waiters, want at most 2", got, owners)
	}

	leases[3].Release()
	select {
	case l := <-waiters[3]:
		l.Release()
	case <-time.After(time.Second):
		t.Fatal("the waiter of the owner that released wasn't woken within 1s")
	}
	for i, w := range waiters {
		if i == 3 {
			continue
		}
		select {
		case <-w:
			t.Fatalf("owner %d got a lease while its first one was still held", i)
		default:
		}
	}

	// the admin api raises limits outside Reserve, and that still wakes waiters
	if err := store.SetLimit(ctx, "did:plc:owner5", quota.ResourceWorkflows, 2); err != nil {
		t.Fatal(err)
	}
	select {
	case l := <-waiters[5]:
		l.Release()
	case <-time.After(2 * time.Second):
		t.Fatal("a raised limit didn't wake the waiter")
	}
}
