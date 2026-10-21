package webhook

import (
	"context"
	"fmt"
	"io"
	"log/slog"
	"sync"
	"testing"
	"time"
)

// a push or pull event can still be dispatching when shutdown closes the service
func TestDispatchWhileClosingDoesNotPanic(t *testing.T) {
	const dispatchers = 8
	// the queue never fills, so the saturated path (and its db) stays out of this
	s := &Service{
		logger: slog.New(slog.NewTextHandler(io.Discard, nil)),
		jobs:   make(chan deliveryJob, dispatchers*4000*2),
	}

	var mu sync.Mutex
	var panics []string
	closed := make(chan struct{})
	var wg sync.WaitGroup
	for range dispatchers {
		wg.Go(func() {
			defer func() {
				if p := recover(); p != nil {
					mu.Lock()
					panics = append(panics, fmt.Sprint(p))
					mu.Unlock()
				}
			}()
			for range 4000 {
				s.dispatch(deliveryJob{event: "push"})
			}
			// these always land after close returned
			<-closed
			for range 100 {
				s.dispatch(deliveryJob{event: "push"})
			}
		})
	}

	done := make(chan struct{})
	go func() {
		s.Close(context.Background())
		close(done)
	}()
	select {
	case <-done:
	case <-time.After(5 * time.Second):
		t.Fatal("Close did not return")
	}
	close(closed)
	wg.Wait()

	mu.Lock()
	defer mu.Unlock()
	if len(panics) > 0 {
		t.Fatalf("dispatch panicked while the service closed: %d panics, first %q", len(panics), panics[0])
	}
}

func TestCloseTwiceIsFine(t *testing.T) {
	s := &Service{
		logger: slog.New(slog.NewTextHandler(io.Discard, nil)),
		jobs:   make(chan deliveryJob, 1),
	}
	s.Close(context.Background())
	s.Close(context.Background())
}
