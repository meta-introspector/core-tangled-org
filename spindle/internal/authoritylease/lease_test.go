package authoritylease

import (
	"context"
	"testing"
	"testing/synctest"
	"time"
)

func TestWatchClosesAnExpiredLeaseWhileRenewalIsBlocked(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		started, release := make(chan struct{}), make(chan struct{})
		until := time.Now().Add(Lifetime)
		ctx, stop := Watch(t.Context(), until, time.Now, func(context.Context) (time.Time, error) {
			close(started)
			<-release
			return time.Now().Add(Lifetime), nil
		})
		defer stop()
		defer close(release)
		<-started
		<-ctx.Done()
		if time.Now() != until {
			t.Fatalf("lease ended at %v, want %v", time.Now(), until)
		}
	})
}
