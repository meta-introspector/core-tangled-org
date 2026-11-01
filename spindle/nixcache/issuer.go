package nixcache

import (
	"context"
	"crypto/rsa"
	"fmt"
	"sync"
	"time"

	"tangled.org/core/spindle/models"
)

// how long the issuer's own token for creating a cache and reading its key lives
const setupTokenTTL = time.Minute

// Issuer hands each run tokens for its repo's cache, and no other.
type Issuer struct {
	Client Client
	Key    *rsa.PrivateKey

	mu         sync.Mutex
	publicKeys map[string]string
}

func (i *Issuer) Grant(ctx context.Context, repoDID, sub string, trusted bool, expires time.Time) (*models.NixCacheGrant, error) {
	cache, err := CacheName(repoDID)
	if err != nil {
		return nil, err
	}
	publicKey, err := i.ensureCache(ctx, cache)
	if err != nil {
		return nil, err
	}

	grant := &models.NixCacheGrant{Cache: cache, PublicKey: publicKey}
	if grant.PullToken, err = MintToken(i.Key, sub, cache, Grant{Pull: true}, expires); err != nil {
		return nil, err
	}
	if trusted {
		if grant.PushToken, err = MintToken(i.Key, sub, cache, Grant{Pull: true, Push: true}, expires); err != nil {
			return nil, err
		}
	}
	return grant, nil
}

// attic isn't called under the lock; creating a cache is idempotent
func (i *Issuer) ensureCache(ctx context.Context, cache string) (string, error) {
	i.mu.Lock()
	publicKey, ok := i.publicKeys[cache]
	i.mu.Unlock()
	if ok {
		return publicKey, nil
	}

	token, err := MintToken(i.Key, "spindle", cache, Grant{Create: true, Pull: true}, time.Now().Add(setupTokenTTL))
	if err != nil {
		return "", err
	}
	if err := i.Client.CreateCache(ctx, token, cache); err != nil {
		return "", fmt.Errorf("creating attic cache %s: %w", cache, err)
	}
	publicKey, err = i.Client.PublicKey(ctx, token, cache)
	if err != nil {
		return "", fmt.Errorf("reading attic cache %s: %w", cache, err)
	}

	i.mu.Lock()
	defer i.mu.Unlock()
	if i.publicKeys == nil {
		i.publicKeys = map[string]string{}
	}
	i.publicKeys[cache] = publicKey
	return publicKey, nil
}
