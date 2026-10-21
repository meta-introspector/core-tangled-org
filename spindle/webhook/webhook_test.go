package webhook

import (
	"context"
	"fmt"
	"path/filepath"
	"sync"
	"testing"
	"time"

	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
)

func newTestDB(t *testing.T) *db.DB {
	t.Helper()
	database, err := db.Make(context.Background(), filepath.Join(t.TempDir(), "spindle.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { database.Close() })
	return database
}

func hookJob(ctx context.Context, url string) deliveryJob {
	hook := models.Webhook{Id: 1, Url: url, Active: true, Events: []string{"push"}}
	return deliveryJob{ctx: ctx, webhook: hook, event: "push", userAgent: "test", payload: []byte("{}")}
}

// a push or pull event can still be dispatching when shutdown closes the service
func TestDispatchWhileClosingDoesNotPanic(t *testing.T) {
	const dispatchers = 8
	s := New(newTestDB(t), true)
	// a cancelled job fails at once, so nothing here waits on a network
	dead, cancel := context.WithCancel(context.Background())
	cancel()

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
			for range 300 {
				s.dispatch(hookJob(dead, "http://hook.test/x"))
			}
			// these always land after close returned
			<-closed
			for range 50 {
				s.dispatch(hookJob(dead, "http://hook.test/x"))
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
	case <-time.After(30 * time.Second):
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
	s := New(newTestDB(t), true)
	s.Close(context.Background())
	s.Close(context.Background())
}
