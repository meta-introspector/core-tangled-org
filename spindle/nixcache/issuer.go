package nixcache

import (
	"context"
	"crypto/rsa"
	"fmt"
	"sync"
	"time"

	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/quota"
)

const tokenTTL = time.Minute

// Limits treats a nil limit from LimitFor as unlimited.
type Limits interface {
	LimitFor(ctx context.Context, scope quota.Scope, did, resource string) (*int64, error)
}

// Grants keeps each run token's life until it expires, so eviction spares what a live token can still read
type Grants interface {
	RecordNixGrant(ctx context.Context, expires time.Time, life time.Duration) error
	LongestLiveNixGrant(ctx context.Context, now time.Time) (time.Duration, error)
}

type Issuer struct {
	Client Client
	Key    *rsa.PrivateKey
	Grants Grants
	// a trusted run may upload 2x the lower of its repo and owner cache limits, else RunUploadBytes
	Limits         Limits
	RunUploadBytes int64

	mu         sync.Mutex
	publicKeys map[string]string
}

func (i *Issuer) Grant(ctx context.Context, repoDID, ownerDID, sub string, trusted bool, expires time.Time) (*models.NixCacheGrant, error) {
	cache, err := CacheName(repoDID)
	if err != nil {
		return nil, err
	}
	publicKey, err := i.ensureCache(ctx, cache)
	if err != nil {
		return nil, err
	}

	if i.Grants != nil {
		if err := i.Grants.RecordNixGrant(ctx, expires, time.Until(expires)); err != nil {
			return nil, err
		}
	}
	grant := &models.NixCacheGrant{Cache: cache, PublicKey: publicKey}
	if grant.PullToken, err = MintToken(i.Key, sub, cache, Grant{Pull: true}, expires); err != nil {
		return nil, err
	}
	if trusted {
		if grant.PushToken, err = MintToken(i.Key, sub, cache, Grant{Pull: true, Push: true}, expires); err != nil {
			return nil, err
		}
		if grant.MaxUploadBytes, err = i.runUploadBytes(ctx, repoDID, ownerDID); err != nil {
			return nil, err
		}
	}
	return grant, nil
}

func (i *Issuer) runUploadBytes(ctx context.Context, repoDID, ownerDID string) (int64, error) {
	if i.Limits == nil {
		return i.RunUploadBytes, nil
	}
	var lowest *int64
	for _, s := range []struct {
		scope quota.Scope
		did   string
	}{{quota.ScopeRepo, repoDID}, {quota.ScopeUser, ownerDID}} {
		limit, err := i.Limits.LimitFor(ctx, s.scope, s.did, quota.ResourceCacheStorageBytes)
		if err != nil {
			return 0, err
		}
		if limit != nil && (lowest == nil || *limit < *lowest) {
			lowest = limit
		}
	}
	if lowest == nil {
		return i.RunUploadBytes, nil
	}
	return quota.SoftCeiling(*lowest), nil
}

func (i *Issuer) DeletePaths(ctx context.Context, cache string, storePathHashes []string) ([]string, error) {
	token, err := i.token(cache, Grant{Delete: true})
	if err != nil {
		return nil, err
	}
	return i.Client.DeletePaths(ctx, token, cache, storePathHashes)
}

// attic needs push to answer this, so the token gets both.
func (i *Issuer) MissingPaths(ctx context.Context, cache string, storePathHashes []string) ([]string, error) {
	token, err := i.token(cache, Grant{Pull: true, Push: true})
	if err != nil {
		return nil, err
	}
	return i.Client.MissingPaths(ctx, token, cache, storePathHashes)
}

func (i *Issuer) token(cache string, g Grant) (string, error) {
	return MintToken(i.Key, "spindle", cache, g, time.Now().Add(tokenTTL))
}

// two grants can race past the lock here, which is fine since creating is idempotent
func (i *Issuer) ensureCache(ctx context.Context, cache string) (string, error) {
	i.mu.Lock()
	publicKey, ok := i.publicKeys[cache]
	i.mu.Unlock()
	if ok {
		return publicKey, nil
	}

	token, err := i.token(cache, Grant{Create: true, Pull: true, ConfigureCache: true, ConfigureRetention: true})
	if err != nil {
		return "", err
	}
	if err := i.Client.CreateCache(ctx, token, cache); err != nil {
		return "", fmt.Errorf("creating attic cache %s: %w", cache, err)
	}
	// keep attic's gc off, since the spindle index decides what leaves a repo's cache
	if err := i.Client.SetRetention(ctx, token, cache, 0); err != nil {
		return "", fmt.Errorf("turning off attic gc for cache %s: %w", cache, err)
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
