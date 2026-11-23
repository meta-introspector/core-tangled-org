package serviceauth

import (
	"crypto/sha256"
	"errors"
	"sync"
	"testing"
	"testing/synctest"
	"time"

	"github.com/golang-jwt/jwt/v5"
)

func TestReplayClaimsRequireIDAndBoundedLifetime(t *testing.T) {
	now := time.Now().Truncate(time.Second)
	ordinary := jwt.NewNumericDate(now.Add(time.Minute))
	for _, tc := range []struct {
		name string
		id   string
		exp  *jwt.NumericDate
		ok   bool
	}{
		{"ordinary", "id", ordinary, true},
		{"no jti", "", ordinary, false},
		{"no expiry", "id", nil, false},
		{"too much time left", "id", jwt.NewNumericDate(now.Add(replayMaxLife + time.Second)), false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			claims := jwt.RegisteredClaims{ID: tc.id, ExpiresAt: tc.exp}
			if err := checkReplayClaims(claims, now); (err == nil) != tc.ok {
				t.Fatalf("replay claims: %v, want success %v", err, tc.ok)
			}
		})
	}
}

func TestReplayGuardDoesNotEvictLiveClaims(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		var guard ReplayGuard
		first, next := sha256.Sum256([]byte("first")), sha256.Sum256([]byte("next"))
		if err := guard.claim(first, 1); err != nil {
			t.Fatal(err)
		}
		time.Sleep(replayMaxLife)
		if err := guard.claim(next, 1); !errors.Is(err, ErrReplayGuardFull) {
			t.Fatalf("guard at capacity: %v, want full", err)
		}
		if err := guard.claim(first, 1); err == nil || errors.Is(err, ErrReplayGuardFull) {
			t.Fatalf("existing claim in leeway: %v, want already used", err)
		}
		time.Sleep(claimLeeway + time.Nanosecond)
		if err := guard.claim(next, 1); err != nil {
			t.Fatalf("after expiry: %v, want success", err)
		}
	})
}

func TestReplayGuardClaimsOnceConcurrently(t *testing.T) {
	var guard ReplayGuard
	key := sha256.Sum256([]byte("concurrent"))
	const claims = 16
	start := make(chan struct{})
	results := make(chan error, claims)
	var ready sync.WaitGroup
	for range claims {
		ready.Go(func() {
			<-start
			results <- guard.claim(key, claims)
		})
	}
	close(start)
	ready.Wait()
	close(results)
	var accepted int
	for err := range results {
		if err == nil {
			accepted++
		}
	}
	if accepted != 1 {
		t.Fatalf("accepted %d claims, want one", accepted)
	}
}
