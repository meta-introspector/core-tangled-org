package reposync

import (
	"context"
	"sync"
)

// one slot pool shared by the push feed and the HTTP triggers
const maxConcurrentDeploys = 4

type entry struct {
	ch   chan struct{} // cap 1, held while a deploy syncs the repo
	refs int
}

type Registry struct {
	mu       sync.Mutex
	locks    map[string]*entry
	slots    chan struct{}
	draining bool
	active   sync.WaitGroup
}

func New() *Registry {
	return &Registry{
		locks: make(map[string]*entry),
		slots: make(chan struct{}, maxConcurrentDeploys),
	}
}

func (r *Registry) Begin() (func(), bool) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.draining {
		return nil, false
	}
	r.active.Add(1)
	return r.active.Done, true
}

func (r *Registry) Drain() {
	r.mu.Lock()
	r.draining = true
	r.mu.Unlock()
	r.active.Wait()
}

// Acquire takes a deploy slot; the returned func releases it.
func (r *Registry) Acquire(ctx context.Context) (func(), error) {
	select {
	case r.slots <- struct{}{}:
		return func() { <-r.slots }, nil
	case <-ctx.Done():
		return nil, ctx.Err()
	}
}

// TryAcquire reports false when the pool is full; the push feed drops the deploy.
func (r *Registry) TryAcquire() (func(), bool) {
	select {
	case r.slots <- struct{}{}:
		return func() { <-r.slots }, true
	default:
		return nil, false
	}
}

// Lock serializes deploys per repository; idle entries are dropped.
func (r *Registry) Lock(ctx context.Context, repoDid string) (func(), error) {
	e := r.ref(repoDid)
	select {
	case e.ch <- struct{}{}:
	case <-ctx.Done():
		r.unref(repoDid, e)
		return nil, ctx.Err()
	}
	return func() {
		<-e.ch
		r.unref(repoDid, e)
	}, nil
}

func (r *Registry) ref(repoDid string) *entry {
	r.mu.Lock()
	defer r.mu.Unlock()
	e, ok := r.locks[repoDid]
	if !ok {
		e = &entry{ch: make(chan struct{}, 1)}
		r.locks[repoDid] = e
	}
	e.refs++
	return e
}

func (r *Registry) unref(repoDid string, e *entry) {
	r.mu.Lock()
	defer r.mu.Unlock()
	e.refs--
	if e.refs == 0 {
		delete(r.locks, repoDid)
	}
}
