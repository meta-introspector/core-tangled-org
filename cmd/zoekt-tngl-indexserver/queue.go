package main

import (
	"slices"
	"sync"

	"tangled.org/core/jetstream"
	"tangled.org/core/repoident"
)

// deduplicating index work queue
type Queue struct {
	mu      sync.Mutex
	order   []repoident.RepoDid
	pending map[repoident.RepoDid]queued
	running map[repoident.RepoDid]struct{}
	size    int
}

// ticket holds the jetstream cursor before the event that asked for this index, nil for admin requests
type queued struct {
	req    indexRequest
	ticket *jetstream.Ticket
}

func NewQueue(size int) *Queue {
	return &Queue{
		pending: make(map[repoident.RepoDid]queued),
		running: make(map[repoident.RepoDid]struct{}),
		size:    size,
	}
}

func (q *Queue) Enqueue(req indexRequest, ticket *jetstream.Ticket) bool {
	q.mu.Lock()
	defer q.mu.Unlock()

	if old, exists := q.pending[req.Repo]; exists {
		if ticket == nil {
			// an admin request holds no cursor, so the push it replaces keeps holding it
			ticket = old.ticket
		} else {
			// the newer event still holds the cursor, so the replaced one may let it go
			old.ticket.Done()
		}
		q.pending[req.Repo] = queued{req: req, ticket: ticket} // replace payload, keep position
		return true
	}

	if len(q.order) >= q.size {
		return false // queue full
	}

	q.order = append(q.order, req.Repo)
	q.pending[req.Repo] = queued{req: req, ticket: ticket}
	return true
}

func (q *Queue) Pop() (queued, bool) {
	q.mu.Lock()
	defer q.mu.Unlock()

	for i, did := range q.order {
		if _, busy := q.running[did]; busy {
			continue
		}
		q.order = slices.Delete(q.order, i, i+1)
		if len(q.order) == 0 {
			q.order = nil
		}
		item := q.pending[did]
		delete(q.pending, did)
		q.running[did] = struct{}{}
		return item, true
	}
	return queued{}, false
}

func (q *Queue) Start(did repoident.RepoDid) bool {
	q.mu.Lock()
	defer q.mu.Unlock()

	if _, busy := q.running[did]; busy {
		return false
	}
	q.running[did] = struct{}{}
	return true
}

func (q *Queue) Finish(did repoident.RepoDid) {
	q.mu.Lock()
	defer q.mu.Unlock()

	delete(q.running, did)
}

// DropTickets lets shutdown save the cursor before every queued event, so the next start replays them
func (q *Queue) DropTickets() {
	q.mu.Lock()
	defer q.mu.Unlock()

	for _, item := range q.pending {
		item.ticket.Drop()
	}
}

func (q *Queue) Snapshot() []indexRequest {
	q.mu.Lock()
	defer q.mu.Unlock()

	out := make([]indexRequest, 0, len(q.order))
	for _, did := range q.order {
		if item, ok := q.pending[did]; ok {
			out = append(out, item.req)
		}
	}
	return out
}
