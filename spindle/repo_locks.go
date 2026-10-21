package spindle

import (
	"sync"
	"sync/atomic"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

const lockStripes = 8192

// allocated once with the Spindle. two dids that hash to one stripe just take turns, and every
// holder only does db work under it, so that costs nothing worth a table of locks per did
type stripedLocks [lockStripes]sync.Mutex

// fnv-1a by hand, a hash.Hash would allocate on every call
func fnv32a(s string) uint32 {
	h := uint32(2166136261)
	for i := 0; i < len(s); i++ {
		h ^= uint32(s[i])
		h *= 16777619
	}
	return h
}

func stripeOf(did syntax.DID) uint32 {
	return fnv32a(string(did)) % lockStripes
}

// a value that only points at the mutex, so holding a lock costs no allocation
type heldLock struct{ mu *sync.Mutex }

func (h heldLock) Unlock() { h.mu.Unlock() }

func (t *stripedLocks) lock(did syntax.DID) heldLock {
	mu := &t[stripeOf(did)]
	mu.Lock()
	return heldLock{mu}
}

// short, only around what gets written, so a hung knot or git fetch can't hold anything else up
func (s *Spindle) lockRepo(repoDid syntax.DID) heldLock {
	return s.repoLocks.lock(repoDid)
}

var lastTurn atomic.Int64

// a refresh reads from knots before it writes, so what it read can be stale by then. its turn is
// the time it started, and what it writes only goes in if no later turn wrote first
type repoTurn struct {
	s   *Spindle
	did syntax.DID
	seq int64
}

func (s *Spindle) beginTurn(did syntax.DID) *repoTurn {
	for {
		last := lastTurn.Load()
		seq := max(time.Now().UnixNano(), last+1)
		if lastTurn.CompareAndSwap(last, seq) {
			return &repoTurn{s: s, did: did, seq: seq}
		}
	}
}

// the sequence is compared and stored under the repo lock, right before fn writes
func (r *repoTurn) apply(fn func() error) (applied bool, err error) {
	defer r.s.lockRepo(r.did).Unlock()
	applied, err = r.s.db.AdvanceRepoTurn(r.did, r.seq, time.Now())
	if err != nil || !applied {
		return false, err
	}
	return true, fn()
}
