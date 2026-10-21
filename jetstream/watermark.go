package jetstream

import (
	"context"
	"sync"
	"sync/atomic"
)

// the cursor only moves past an event once every event read before it is done too, so a crash
// replays whatever was still in flight anywhere
type watermark struct {
	mu      sync.Mutex
	front   uint64
	pending []mark
}

type mark struct {
	us   int64
	done bool
}

// one event the reader handed on. it has to reach Done or the cursor never moves past it again,
// and a ticket dropped on purpose leaves the cursor before it so the next start reads it again
type Ticket struct {
	j  *JetstreamClient
	id uint64
	us int64
}

func (j *JetstreamClient) ticket(us int64) *Ticket {
	w := &j.marks
	w.mu.Lock()
	defer w.mu.Unlock()
	id := w.front + uint64(len(w.pending))
	w.pending = append(w.pending, mark{us: us})
	return &Ticket{j: j, id: id, us: us}
}

// safe on a nil ticket, which is what an event handled outside the client has
func (t *Ticket) Done() {
	if t == nil {
		return
	}
	w := &t.j.marks
	w.mu.Lock()
	defer w.mu.Unlock()
	if t.id < w.front {
		return
	}
	w.pending[t.id-w.front].done = true
	var newest int64
	moved := false
	for len(w.pending) > 0 && w.pending[0].done {
		newest, moved = w.pending[0].us, true
		w.pending = w.pending[1:]
		w.front++
	}
	// replayed events after a reconnect are older than ones already behind the cursor
	if moved && newest+1 > t.j.lastSeenUs.Load() {
		t.j.lastSeenUs.Store(newest + 1)
	}
}

type holdKey struct{}

type hold struct {
	ticket *Ticket
	held   atomic.Bool
}

// takes the event's ticket from the processor's context, so the cursor waits for the caller's Done
// instead of the processor returning. call it before the processor returns. nil outside the client
func Hold(ctx context.Context) *Ticket {
	h, ok := ctx.Value(holdKey{}).(*hold)
	if !ok {
		return nil
	}
	h.held.Store(true)
	return h.ticket
}
