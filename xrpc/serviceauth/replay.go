package serviceauth

import (
	"container/list"
	"crypto/sha256"
	"errors"
	"net/http"
	"strings"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/golang-jwt/jwt/v5"
)

const (
	replayMaxLife = 5 * time.Minute
	replayMax     = 1 << 16
)

var ErrReplayGuardFull = errors.New("service token replay guard is full")

type ReplayGuard struct {
	mu     sync.Mutex
	seen   map[[sha256.Size]byte]struct{}
	claims list.List
}

type claimedToken struct {
	key   [sha256.Size]byte
	until time.Time
}

// check the caller is allowed first, because VerifyServiceAuth accepts any valid did and strangers could fill the guard
func (g *ReplayGuard) Claim(r *http.Request) error {
	issuer, ok := r.Context().Value(ActorDid).(syntax.DID)
	if !ok {
		return errors.New("token has not been verified")
	}
	token := strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer ")
	var claims jwt.RegisteredClaims
	if _, _, err := jwt.NewParser().ParseUnverified(token, &claims); err != nil {
		return err
	}
	if err := checkReplayClaims(claims, time.Now()); err != nil {
		return err
	}
	key := sha256.Sum256([]byte(issuer.String() + "\x00" + claims.ID))
	return g.claim(key, replayMax)
}

func checkReplayClaims(claims jwt.RegisteredClaims, now time.Time) error {
	if claims.ID == "" {
		return errors.New("token has no jti")
	}
	if claims.ExpiresAt == nil || claims.ExpiresAt.After(now.Add(replayMaxLife)) {
		return errors.New("token lives too long to track")
	}
	return nil
}

func (g *ReplayGuard) claim(key [sha256.Size]byte, capacity int) error {
	g.mu.Lock()
	defer g.mu.Unlock()
	now := time.Now()
	for front := g.claims.Front(); front != nil; front = g.claims.Front() {
		claim := front.Value.(claimedToken)
		if !now.After(claim.until) {
			break
		}
		delete(g.seen, claim.key)
		g.claims.Remove(front)
	}
	if _, ok := g.seen[key]; ok {
		return errors.New("token was already used")
	}
	if len(g.seen) >= capacity {
		return ErrReplayGuardFull
	}
	if g.seen == nil {
		g.seen = make(map[[sha256.Size]byte]struct{})
	}
	g.seen[key] = struct{}{}
	g.claims.PushBack(claimedToken{key, now.Add(replayMaxLife + claimLeeway)})
	return nil
}
