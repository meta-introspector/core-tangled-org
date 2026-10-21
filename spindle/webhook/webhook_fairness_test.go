package webhook

import (
	"context"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"
)

func TestHungTargetDoesNotStarveOtherTargets(t *testing.T) {
	database := newTestDB(t)

	var mu sync.Mutex
	arrived := map[string]bool{}
	fast := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		arrived[r.URL.Path] = true
		mu.Unlock()
	}))
	t.Cleanup(fast.Close)

	stop := make(chan struct{})
	hung := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-stop:
		case <-r.Context().Done():
		}
	}))
	t.Cleanup(hung.Close)

	s := New(database, true)
	// lifo, so the service drains before hung.Close cuts its requests
	t.Cleanup(func() {
		ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
		defer cancel()
		s.Close(ctx)
	})
	t.Cleanup(func() { close(stop) })

	// more than the queue holds, all to one host that never answers
	for i := range 300 {
		s.dispatch(hookJob(context.Background(), fmt.Sprintf("%s/hung%d", hung.URL, i)))
	}
	// lanes are per hostname, so localhost is its own lane apart from 127.0.0.1
	otherHost := strings.Replace(fast.URL, "127.0.0.1", "localhost", 1)
	const healthy = 5
	for i := range healthy {
		s.dispatch(hookJob(context.Background(), fmt.Sprintf("%s/ok%d", otherHost, i)))
	}

	deadline := time.Now().Add(5 * time.Second)
	for {
		mu.Lock()
		got := len(arrived)
		mu.Unlock()
		if got == healthy {
			return
		}
		if time.Now().After(deadline) {
			t.Fatalf("%d of %d healthy deliveries arrived within 5s while another target hung", got, healthy)
		}
		time.Sleep(20 * time.Millisecond)
	}
}
