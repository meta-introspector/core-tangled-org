package jetstream

import (
	"context"
	"fmt"
	"log/slog"
	"sync"
	"sync/atomic"
	"time"

	"github.com/bluesky-social/jetstream/pkg/client"
	"github.com/bluesky-social/jetstream/pkg/client/schedulers/sequential"
	"github.com/bluesky-social/jetstream/pkg/models"
	"tangled.org/core/log"
)

const (
	gapRewind      = time.Second
	reconnectDelay = time.Second
	// shutdown saves the cursor after this even if events are still held
	heldGrace = 30 * time.Second
)

type DB interface {
	GetLastTimeUs() (int64, error)
	SaveLastTimeUs(int64) error
}

type Set[T comparable] map[T]struct{}

type JetstreamClient struct {
	cfg    *client.ClientConfig
	client *client.Client
	ident  string
	l      *slog.Logger

	logDids         bool
	wantedDids      Set[string]
	unfilteredNsids Set[string]
	db              DB
	waitForDid      bool
	mu              sync.RWMutex

	lastSeenUs atomic.Int64
	marks      watermark
	holding    atomic.Int64

	// the first event of each connection clears it, so the gap check runs once
	anchorUs atomic.Int64
	onGap    func(context.Context)

	done chan struct{}
}

func (j *JetstreamClient) AddDid(did string) {
	if did == "" {
		return
	}

	if j.logDids {
		j.l.Info("adding did to in-memory filter", "did", did)
	}
	j.mu.Lock()
	j.wantedDids[did] = struct{}{}
	j.mu.Unlock()
}

// call before StartJetstream, fn runs on the reader so don't block in it
func (j *JetstreamClient) SetGapHandler(fn func(context.Context)) {
	j.onGap = fn
}

func (j *JetstreamClient) ExemptCollection(nsid string) {
	j.mu.Lock()
	j.unfilteredNsids[nsid] = struct{}{}
	j.mu.Unlock()
}

func (j *JetstreamClient) RemoveDid(did string) {
	if did == "" {
		return
	}

	if j.logDids {
		j.l.Info("removing did from in-memory filter", "did", did)
	}
	j.mu.Lock()
	delete(j.wantedDids, did)
	j.mu.Unlock()
}

type processor func(context.Context, *models.Event) error

func (j *JetstreamClient) withDidFilter(processFunc processor) processor {
	// since this closure references j.WantedDids; it should auto-update
	// existing instances of the closure when j.WantedDids is mutated
	return func(ctx context.Context, evt *models.Event) error {
		if anchor := j.anchorUs.Swap(0); anchor != 0 && evt.TimeUS > anchor && j.onGap != nil {
			j.l.Warn("jetstream history no longer reaches the last event seen", "last", anchor, "first", evt.TimeUS)
			j.onGap(ctx)
		}

		ticket := j.ticket(evt.TimeUS)
		h := &hold{ticket: ticket}
		ctx = context.WithValue(ctx, holdKey{}, h)

		j.mu.RLock()
		// empty filter => all dids allowed
		matches := len(j.wantedDids) == 0
		if !matches {
			if _, ok := j.wantedDids[evt.Did]; ok {
				matches = true
			}
		}
		if !matches && evt.Commit != nil {
			if _, ok := j.unfilteredNsids[evt.Commit.Collection]; ok {
				matches = true
			}
		}
		j.mu.RUnlock()

		var err error
		if matches {
			err = processFunc(ctx, evt)
		}
		if err != nil && ctx.Err() != nil {
			// shutdown cut this event short, so the cursor stays before it and the next start replays it
			return err
		}

		if !h.held.Load() {
			ticket.Done()
		}
		return err
	}
}

func NewJetstreamClient(endpoint, ident string, collections []string, cfg *client.ClientConfig, logger *slog.Logger, db DB, waitForDid, logDids bool) (*JetstreamClient, error) {
	if cfg == nil {
		cfg = client.DefaultClientConfig()
		cfg.WebsocketURL = endpoint
		cfg.WantedCollections = collections
	}

	return &JetstreamClient{
		cfg:             cfg,
		ident:           ident,
		db:              db,
		l:               logger,
		wantedDids:      make(map[string]struct{}),
		unfilteredNsids: make(map[string]struct{}),

		logDids: logDids,

		// This will make the goroutine in StartJetstream wait until
		// j.wantedDids has been populated, typically using addDids.
		waitForDid: waitForDid,

		done: make(chan struct{}),
	}, nil
}

// StartJetstream starts the jetstream client and processes events using the provided processFunc.
// The client persists the last time_us cursor itself via the DB it was constructed with.
func (j *JetstreamClient) StartJetstream(ctx context.Context, processFunc func(context.Context, *models.Event) error) error {
	logger := j.l

	sched := sequential.NewScheduler(j.ident, logger, j.withDidFilter(processFunc))

	client, err := client.NewClient(j.cfg, logger, sched)
	if err != nil {
		return fmt.Errorf("failed to create jetstream client: %w", err)
	}
	j.client = client

	go func() {
		defer close(j.done)
		if j.waitForDid && !j.waitForWantedDid(ctx) {
			return
		}
		logger.Info("done waiting for did")

		ticked := make(chan struct{})
		go func() {
			defer close(ticked)
			j.periodicLastTimeSave(ctx)
		}()

		j.connectAndRead(ctx)
		<-ticked
		j.waitForHeld()
		// save last, nothing may move the cursor once it runs
		j.saveLastSeen(ctx)
	}()

	return nil
}

func (j *JetstreamClient) waitForHeld() {
	for deadline := time.Now().Add(heldGrace); j.holding.Load() > 0 && time.Now().Before(deadline); {
		time.Sleep(10 * time.Millisecond)
	}
}

// one past the last finished event, not the event itself
func (j *JetstreamClient) LastSeenUs() int64 {
	return j.lastSeenUs.Load()
}

// wait on it before closing the db, the final cursor save needs it open
// it never closes if StartJetstream wasn't called
func (j *JetstreamClient) Done() <-chan struct{} {
	return j.done
}

func (j *JetstreamClient) waitForWantedDid(ctx context.Context) bool {
	for {
		j.mu.RLock()
		hasDid := len(j.wantedDids) != 0
		j.mu.RUnlock()
		if hasDid {
			return true
		}
		select {
		case <-ctx.Done():
			return false
		case <-time.After(time.Second):
		}
	}
}

func (j *JetstreamClient) connectAndRead(ctx context.Context) {
	l := log.FromContext(ctx)
	for {
		cursor := j.resume(ctx)

		// the read only sees ctx between messages, so waiting on it hangs on a quiet stream
		read := make(chan error, 1)
		go func() { read <- j.client.ConnectAndRead(ctx, cursor) }()

		select {
		case <-ctx.Done():
			l.Info("context done, stopping jetstream")
			return
		case err := <-read:
			if err != nil {
				l.Error("error reading jetstream", "error", err)
			}
		}

		// a refused connect fails instantly, so wait or this spins
		select {
		case <-ctx.Done():
			return
		case <-time.After(reconnectDelay):
		}
	}
}

// save cursor periodically
func (j *JetstreamClient) periodicLastTimeSave(ctx context.Context) {
	ticker := time.NewTicker(time.Minute)
	defer ticker.Stop()

	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			j.saveLastSeen(ctx)
		}
	}
}

func (j *JetstreamClient) resume(ctx context.Context) *int64 {
	cursor := j.resumeCursor(ctx)
	j.anchorUs.Store(0)
	if cursor == nil || j.onGap == nil || *cursor <= 0 {
		return cursor
	}
	// cursor sits one past its event, hence the -1
	j.anchorUs.Store(*cursor - 1)
	rewound := max(*cursor-gapRewind.Microseconds(), 0)
	return &rewound
}

func (j *JetstreamClient) resumeCursor(ctx context.Context) *int64 {
	if seen := j.lastSeenUs.Load(); seen != 0 {
		return &seen
	}
	return j.getLastTimeUs(ctx)
}

// the saved cursor is always an event time_us, never a wall clock
func (j *JetstreamClient) getLastTimeUs(ctx context.Context) *int64 {
	l := log.FromContext(ctx)
	lastTimeUs, err := j.db.GetLastTimeUs()
	if err != nil {
		l.Warn("couldn't get last time us, starting from now", "error", err)
		return nil
	}

	l.Info("found last time_us", "time_us", lastTimeUs)
	return &lastTimeUs
}

func (j *JetstreamClient) saveLastSeen(ctx context.Context) {
	if seen := j.lastSeenUs.Load(); seen != 0 {
		if err := j.db.SaveLastTimeUs(seen); err != nil {
			log.FromContext(ctx).Error("failed to save cursor", "error", err)
		}
	}
}
