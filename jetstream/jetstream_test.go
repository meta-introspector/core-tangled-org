package jetstream

import (
	"context"
	"errors"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/bluesky-social/jetstream/pkg/models"
	"github.com/gorilla/websocket"
)

type fakeCursorDB struct {
	saved    int64
	savedErr error

	mu  sync.Mutex
	got int64
}

func (f *fakeCursorDB) GetLastTimeUs() (int64, error) { return f.saved, f.savedErr }
func (f *fakeCursorDB) SaveLastTimeUs(us int64) error {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.got = us
	return nil
}

func cursorFor(db DB) int64 {
	j := &JetstreamClient{db: db, wantedDids: make(Set[string])}
	return *j.getLastTimeUs(context.Background())
}

func newGapClient(db DB, gaps *int) *JetstreamClient {
	j := &JetstreamClient{db: db, l: slog.Default(), wantedDids: make(Set[string])}
	j.SetGapHandler(func(context.Context) { *gaps++ })
	return j
}

const twoDaysUs = int64(2 * 24 * 60 * 60 * 1000 * 1000)

func TestStaleCursorIsHonored(t *testing.T) {
	old := time.Now().UnixMicro() - 5*twoDaysUs
	if got := cursorFor(&fakeCursorDB{saved: old}); got != old {
		t.Fatalf("stale cursor must be honored, not snapped forward: got %d, want %d", got, old)
	}
}

func TestZeroCursorIsHonored(t *testing.T) {
	if got := cursorFor(&fakeCursorDB{saved: 0}); got != 0 {
		t.Fatalf("cursor 0 must replay from the start: got %d, want 0", got)
	}
}

func TestMissingCursorConnectsLive(t *testing.T) {
	var gaps int
	j := newGapClient(&fakeCursorDB{savedErr: errors.New("no row")}, &gaps)
	if got := j.resume(context.Background()); got != nil {
		t.Fatalf("missing cursor must connect live, got %d", *got)
	}
	_ = j.withDidFilter(func(context.Context, *models.Event) error { return nil })(context.Background(), &models.Event{Did: "did:plc:a", TimeUS: 5})
	if gaps != 0 {
		t.Fatal("a first boot has nothing to catch up on")
	}
}

func TestResumeRewindsASecondFromTheLastEvent(t *testing.T) {
	var gaps int
	j := newGapClient(&fakeCursorDB{saved: 10_000_001}, &gaps)
	if got := j.resume(context.Background()); got == nil || *got != 9_000_001 {
		t.Fatalf("cursor = %v, want 9000001", got)
	}
}

func TestResumeKeepsTheStoredCursorWithoutAGapHandler(t *testing.T) {
	j := &JetstreamClient{db: &fakeCursorDB{saved: 10_000_001}, l: slog.Default(), wantedDids: make(Set[string])}
	if got := j.resume(context.Background()); got == nil || *got != 10_000_001 {
		t.Fatalf("cursor = %v, want the stored one", got)
	}
}

func firstEventAfterResume(t *testing.T, saved, first int64) int {
	t.Helper()
	var gaps int
	j := newGapClient(&fakeCursorDB{saved: saved}, &gaps)
	j.resume(context.Background())
	wrapped := j.withDidFilter(func(context.Context, *models.Event) error { return nil })
	_ = wrapped(context.Background(), &models.Event{Did: "did:plc:a", TimeUS: first})
	_ = wrapped(context.Background(), &models.Event{Did: "did:plc:a", TimeUS: first + 1_000_000})
	return gaps
}

func TestAGapIsReportedWhenTheStreamStartsAfterTheLastEvent(t *testing.T) {
	// last event was 10_000_000, so the stored cursor is 10_000_001
	if got := firstEventAfterResume(t, 10_000_001, 10_000_001); got != 1 {
		t.Fatalf("gap handler ran %d times, want once", got)
	}
}

func TestNoGapWhenTheStreamReplaysTheLastEvent(t *testing.T) {
	for name, first := range map[string]int64{
		"the last event itself": 10_000_000,
		"an earlier event":      9_500_000,
	} {
		if got := firstEventAfterResume(t, 10_000_001, first); got != 0 {
			t.Fatalf("%s: gap handler ran %d times, want none", name, got)
		}
	}
}

func TestLastSeenTracksEveryEventPreFilter(t *testing.T) {
	j := &JetstreamClient{wantedDids: Set[string]{"did:plc:boltless": {}}}
	wrapped := j.withDidFilter(func(context.Context, *models.Event) error { return nil })

	_ = wrapped(context.Background(), &models.Event{Did: "did:plc:akshay", TimeUS: 100})
	if got := j.lastSeenUs.Load(); got != 101 {
		t.Fatalf("filtered-out event must still advance last-seen: got %d, want 101", got)
	}

	_ = wrapped(context.Background(), &models.Event{Did: "did:plc:boltless", TimeUS: 200})
	if got := j.lastSeenUs.Load(); got != 201 {
		t.Fatalf("matching event must advance last-seen: got %d, want 201", got)
	}
}

func TestExemptCollectionShouldBypassDidFilter(t *testing.T) {
	j := &JetstreamClient{
		wantedDids:      Set[string]{"did:plc:boltless": {}},
		unfilteredNsids: make(Set[string]),
	}
	j.ExemptCollection("sh.tangled.repo")

	var processed int
	wrapped := j.withDidFilter(func(context.Context, *models.Event) error {
		processed++
		return nil
	})

	_ = wrapped(context.Background(), &models.Event{
		Did: "did:plc:akshay", TimeUS: 100,
		Commit: &models.Commit{Collection: "sh.tangled.repo"},
	})
	if processed != 1 {
		t.Fatal("An exempt collection must reach this processor from an unwanted DID; enrollment is decided later, not by this filter.")
	}

	_ = wrapped(context.Background(), &models.Event{
		Did: "did:plc:akshay", TimeUS: 200,
		Commit: &models.Commit{Collection: "sh.tangled.repo.pull"},
	})
	if processed != 1 {
		t.Fatal("A non-exempt collection must still be filtered by DID.")
	}
}

func TestLastSeenAdvancesAfterProcessing(t *testing.T) {
	j := &JetstreamClient{wantedDids: make(Set[string])}

	var seenDuringProcess int64
	wrapped := j.withDidFilter(func(context.Context, *models.Event) error {
		seenDuringProcess = j.lastSeenUs.Load()
		return nil
	})

	_ = wrapped(context.Background(), &models.Event{Did: "did:plc:boltless", TimeUS: 500})

	if seenDuringProcess == 501 {
		t.Fatal("cursor advanced before the event finished processing; a crash mid-process would skip it")
	}
	if got := j.lastSeenUs.Load(); got != 501 {
		t.Fatalf("cursor must advance once processing returns: got %d, want 501", got)
	}
}

func TestShutdownLeavesTheCursorBeforeTheCutEvent(t *testing.T) {
	j := &JetstreamClient{wantedDids: make(Set[string])}
	ctx, cancel := context.WithCancel(context.Background())
	wrapped := j.withDidFilter(func(ctx context.Context, _ *models.Event) error {
		cancel()
		return ctx.Err()
	})

	_ = wrapped(ctx, &models.Event{Did: "did:plc:boltless", TimeUS: 700})
	if got := j.lastSeenUs.Load(); got != 0 {
		t.Fatalf("cursor moved past an event shutdown cut short: got %d, want it untouched", got)
	}
}

func TestAFailingEventStillAdvancesTheCursor(t *testing.T) {
	j := &JetstreamClient{wantedDids: make(Set[string])}
	wrapped := j.withDidFilter(func(context.Context, *models.Event) error {
		return errors.New("bad record")
	})

	_ = wrapped(context.Background(), &models.Event{Did: "did:plc:boltless", TimeUS: 800})
	if got := j.lastSeenUs.Load(); got != 801 {
		t.Fatalf("a record that fails on its own must not stall the cursor: got %d, want 801", got)
	}
}

// nothing listens on port 1, so every connect fails at once
const refusedEndpoint = "ws://127.0.0.1:1/subscribe"

func startClient(t *testing.T, endpoint string, db DB, waitForDid bool) (*JetstreamClient, context.CancelFunc) {
	t.Helper()
	j, err := NewJetstreamClient(endpoint, "test", nil, nil, slog.Default(), db, waitForDid, false)
	if err != nil {
		t.Fatal(err)
	}
	j.lastSeenUs.Store(42)
	ctx, cancel := context.WithCancel(context.Background())
	if err := j.StartJetstream(ctx, func(context.Context, *models.Event) error { return nil }); err != nil {
		t.Fatal(err)
	}
	return j, cancel
}

func requireStopsWithSavedCursor(t *testing.T, j *JetstreamClient, db *fakeCursorDB, msg string) {
	t.Helper()
	select {
	case <-j.Done():
	case <-time.After(5 * time.Second):
		t.Fatal(msg)
	}
	db.mu.Lock()
	defer db.mu.Unlock()
	if db.got != 42 {
		t.Fatalf("cursor saved at stop = %d, want 42", db.got)
	}
}

func TestDoneClosesOnlyAfterTheFinalCursorSave(t *testing.T) {
	db := &fakeCursorDB{savedErr: errors.New("no row")}
	j, cancel := startClient(t, refusedEndpoint, db, false)
	// long enough to be waiting out a failed connect when the cancel lands
	time.Sleep(50 * time.Millisecond)
	cancel()
	requireStopsWithSavedCursor(t, j, db, "the reconnect loop kept going after its context was cancelled")
}

func TestDoneClosesWhenCancelledBeforeAnyDidArrives(t *testing.T) {
	j, cancel := startClient(t, refusedEndpoint, &fakeCursorDB{}, true)
	cancel()
	select {
	case <-j.Done():
	case <-time.After(5 * time.Second):
		t.Fatal("a client still waiting for its first did ignored shutdown")
	}
}

func TestDoneClosesEvenWhenTheStreamIsQuiet(t *testing.T) {
	connected := make(chan struct{})
	release := make(chan struct{})
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		conn, err := (&websocket.Upgrader{}).Upgrade(w, r, nil)
		if err != nil {
			return
		}
		defer conn.Close()
		close(connected)
		<-release
	}))
	defer srv.Close()
	defer close(release)

	db := &fakeCursorDB{savedErr: errors.New("no row")}
	j, cancel := startClient(t, "ws"+strings.TrimPrefix(srv.URL, "http")+"/subscribe", db, false)
	<-connected
	cancel()
	requireStopsWithSavedCursor(t, j, db, "a stream with no traffic held shutdown hostage, so the final cursor save never ran")
}
