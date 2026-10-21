package spindle

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"hash/fnv"
	"log/slog"
	"runtime/debug"
	"sync"

	"github.com/bluesky-social/jetstream/pkg/models"

	"tangled.org/core/api/org_tangled"
)

const (
	ingestShardCount = 8
	ingestShardQueue = 256
)

var errIngestStopped = errors.New("the ingest shards stopped")

// what a shard needs from the jetstream ticket, Done once the event's work is committed and Drop
// when shutdown cut it short
type ingestTicket interface {
	Done()
	Drop()
}

type ingestItem struct {
	ctx    context.Context
	e      *models.Event
	ticket ingestTicket
}

// events for one repo always land on the same shard, so they apply in the order they were read
// while other repos go on in parallel
type ingestShards struct {
	apply  func(context.Context, *models.Event) error
	queues [ingestShardCount]chan ingestItem
	wg     sync.WaitGroup

	// dispatch holds the read side while it sends, so once a worker has the write side nothing
	// is mid-send and nothing new gets in
	mu      sync.RWMutex
	stopped bool
	quit    chan struct{}
	quitOne sync.Once
}

// the workers stop when ctx does, and whatever they still have queued is dropped
func newIngestShards(ctx context.Context, apply func(context.Context, *models.Event) error) *ingestShards {
	sh := &ingestShards{apply: apply, quit: make(chan struct{})}
	for i := range sh.queues {
		sh.queues[i] = make(chan ingestItem, ingestShardQueue)
		sh.wg.Go(func() { sh.run(ctx, sh.queues[i]) })
	}
	return sh
}

// a declaration belongs to the repo it names, so it queues behind that repo's manifest events
func ingestShardKey(e *models.Event) string {
	if e.Commit != nil && e.Commit.Collection == org_tangled.RepoDeclarationNSID && e.Commit.Operation != models.CommitOperationDelete {
		var declaration org_tangled.RepoDeclaration
		if json.Unmarshal(e.Commit.Record, &declaration) == nil && declaration.Repo != "" {
			return declaration.Repo
		}
	}
	return e.Did
}

func ingestShardOf(key string) int {
	h := fnv.New32a()
	h.Write([]byte(key))
	return int(h.Sum32() % ingestShardCount)
}

// blocks only while the shard's queue is full, and never on anything but the shard's own db work
func (sh *ingestShards) dispatch(ctx context.Context, e *models.Event, ticket ingestTicket) error {
	sh.mu.RLock()
	defer sh.mu.RUnlock()
	if sh.stopped {
		ticket.Drop()
		return errIngestStopped
	}
	select {
	case sh.queues[ingestShardOf(ingestShardKey(e))] <- ingestItem{ctx: ctx, e: e, ticket: ticket}:
		return nil
	case <-ctx.Done():
		ticket.Drop()
		return ctx.Err()
	case <-sh.quit:
		ticket.Drop()
		return errIngestStopped
	}
}

func (sh *ingestShards) run(ctx context.Context, queue chan ingestItem) {
	for {
		select {
		case it := <-queue:
			// select picks at random when both are ready, so a cancelled ctx can still hand over an event
			if ctx.Err() != nil {
				it.ticket.Drop()
				continue
			}
			sh.handle(it)
		case <-ctx.Done():
			sh.quitOne.Do(func() { close(sh.quit) })
			sh.mu.Lock()
			sh.stopped = true
			sh.mu.Unlock()
			for {
				select {
				case it := <-queue:
					it.ticket.Drop()
				default:
					return
				}
			}
		}
	}
}

// a handler that panics on one record would take the process down, and with the cursor staying
// behind the event every start would replay it and die again
func recovered(what string, fn func() error) (err error) {
	defer func() {
		if p := recover(); p != nil {
			slog.Error("handler panicked, skipping it", "what", what, "panic", p, "stack", string(debug.Stack()))
			err = fmt.Errorf("panic in %s: %v", what, p)
		}
	}()
	return fn()
}

func (sh *ingestShards) handle(it ingestItem) {
	err := recovered("ingest shard", func() error { return sh.apply(it.ctx, it.e) })
	// an event shutdown cut short stays unfinished, so the cursor stays before it
	if err != nil && it.ctx.Err() != nil {
		it.ticket.Drop()
		return
	}
	it.ticket.Done()
}

func (sh *ingestShards) wait() { sh.wg.Wait() }
