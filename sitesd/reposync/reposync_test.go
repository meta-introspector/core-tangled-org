package reposync

import (
	"context"
	"errors"
	"testing"
	"time"
)

func TestLockSerializesPerRepoAndHonoursContext(t *testing.T) {
	r := New()
	unlock, err := r.Lock(context.Background(), "did:plc:a")
	if err != nil {
		t.Fatalf("first Lock: %v", err)
	}

	// another repo is not behind the first one
	otherUnlock, err := r.Lock(context.Background(), "did:plc:b")
	if err != nil {
		t.Fatalf("Lock on a free repo: %v", err)
	}
	otherUnlock()

	held := make(chan error, 1)
	go func() {
		unlock, err := r.Lock(context.Background(), "did:plc:a")
		if err == nil {
			unlock()
		}
		held <- err
	}()
	select {
	case err := <-held:
		t.Fatalf("the second Lock returned while the first was held: %v", err)
	case <-time.After(20 * time.Millisecond):
	}

	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Millisecond)
	defer cancel()
	if _, err := r.Lock(ctx, "did:plc:a"); !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("Lock with an expired ctx = %v, want DeadlineExceeded", err)
	}

	unlock()
	select {
	case err := <-held:
		if err != nil {
			t.Fatalf("second Lock after release: %v", err)
		}
	case <-time.After(time.Second):
		t.Fatal("the second Lock never acquired the repo after it was released")
	}
}

// a never-blocking pool would pass a maxConcurrentDeploys-only check
const wantDeployCeiling = 4

func TestAcquireBoundsTheCeiling(t *testing.T) {
	if maxConcurrentDeploys != wantDeployCeiling {
		t.Fatalf("deploy ceiling = %d, want %d", maxConcurrentDeploys, wantDeployCeiling)
	}

	r := New()
	releases := make([]func(), 0, wantDeployCeiling)
	for i := range wantDeployCeiling {
		release, err := r.Acquire(context.Background())
		if err != nil {
			t.Fatalf("Acquire %d: %v", i, err)
		}
		releases = append(releases, release)
	}

	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Millisecond)
	defer cancel()
	if _, err := r.Acquire(ctx); !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("Acquire past the ceiling = %v, want DeadlineExceeded", err)
	}
	if _, ok := r.TryAcquire(); ok {
		t.Fatal("TryAcquire took a slot past the ceiling")
	}

	releases[0]()
	if release, ok := r.TryAcquire(); !ok {
		t.Fatal("TryAcquire found no slot after a release")
	} else {
		release()
	}
	for _, release := range releases[1:] {
		release()
	}
}

func TestDrainWaitsForActiveDeploysAndRejectsNewWork(t *testing.T) {
	r := New()
	finish, ok := r.Begin()
	if !ok {
		t.Fatal("fresh registry refused a deploy")
	}
	drained := make(chan struct{})
	go func() {
		r.Drain()
		close(drained)
	}()
	select {
	case <-drained:
		t.Fatal("drained while a deploy was active")
	case <-time.After(20 * time.Millisecond):
	}
	finish()
	select {
	case <-drained:
	case <-time.After(time.Second):
		t.Fatal("drain did not finish after the deploy")
	}
	if _, ok := r.Begin(); ok {
		t.Fatal("accepted a deploy after drain")
	}
}
