package reposync

import "sync"

type entry struct {
	m    *sync.Mutex
	refs int
}

type Registry struct {
	mu    sync.Mutex
	locks map[string]*entry
}

func New() *Registry {
	return &Registry{locks: make(map[string]*entry)}
}

// Lock serializes deploys per repository and releases the registry slot when
// the last waiter has left, so long-lived executors do not retain one mutex
// per repository ever seen.
func (r *Registry) Lock(repoDid string) func() {
	r.mu.Lock()
	e, ok := r.locks[repoDid]
	if !ok {
		e = &entry{m: &sync.Mutex{}}
		r.locks[repoDid] = e
	}
	e.refs++
	r.mu.Unlock()

	e.m.Lock()
	return func() {
		e.m.Unlock()
		r.mu.Lock()
		e.refs--
		if e.refs == 0 {
			delete(r.locks, repoDid)
		}
		r.mu.Unlock()
	}
}
