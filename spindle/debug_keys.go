package spindle

import (
	"context"
	"encoding/json"
	"fmt"
	"slices"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/hashicorp/golang-lru/v2/expirable"
	gossh "golang.org/x/crypto/ssh"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/models"
)

const (
	debugKeyTTL        = time.Minute
	debugKeysPerHolder = 50
	debugKeyCacheSize  = 512
)

// marshalled keys per did, only successful reads get cached so a pds blip doesn't lock people out for a minute
type debugKeyCache struct {
	once  sync.Once
	byDid *expirable.LRU[syntax.DID, [][]byte]
}

func (c *debugKeyCache) lru() *expirable.LRU[syntax.DID, [][]byte] {
	c.once.Do(func() {
		c.byDid = expirable.NewLRU[syntax.DID, [][]byte](debugKeyCacheSize, nil, debugKeyTTL)
	})
	return c.byDid
}

func (s *Spindle) DebugKeyAllowed(ctx context.Context, repoDid syntax.DID, key gossh.PublicKey) bool {
	_, err := s.AuthorizeDebugKey(ctx, repoDid, key)
	return err == nil
}

func (s *Spindle) AuthorizeDebugKey(ctx context.Context, repoDid syntax.DID, key gossh.PublicKey) (func(context.Context) (time.Time, error), error) {
	grant, err := s.repoAccess().DebugKey(ctx, repoDid, key.Marshal(), s.sshKeysOf)
	if err != nil {
		return nil, err
	}
	return grant.Renew, nil
}

func (s *Spindle) AuthorizeRunDebugKey(ctx context.Context, run models.DebugRun, key gossh.PublicKey) (func(context.Context) (time.Time, error), error) {
	grant, err := s.repoAccess().DebugKeyForRun(ctx, run, key.Marshal(), s.sshKeysOf)
	if err != nil {
		return nil, err
	}
	return grant.Renew, nil
}

func (s *Spindle) sshKeysOf(ctx context.Context, did syntax.DID) ([][]byte, error) {
	cache := s.debugKeys.lru()
	if keys, ok := cache.Get(did); ok {
		return keys, nil
	}
	pds, err := s.pdsOf(ctx, did)
	if err != nil {
		return nil, err
	}
	records, err := s.knots.PdsRecords(ctx, pds, did, org_tangled.KeySshKeyNSID, debugKeysPerHolder)
	if err != nil {
		return nil, fmt.Errorf("listing ssh keys of %s: %w", did, err)
	}
	keys := make([][]byte, 0, len(records))
	for _, raw := range records {
		var record org_tangled.KeySshKey
		if err := json.Unmarshal(raw, &record); err != nil {
			continue
		}
		// usages default to auth and sign when omitted
		if len(record.Usages) > 0 && !slices.Contains(record.Usages, "auth") {
			continue
		}
		parsed, _, _, _, err := gossh.ParseAuthorizedKey([]byte(record.PublicKey))
		if err != nil {
			continue
		}
		keys = append(keys, parsed.Marshal())
	}
	cache.Add(did, keys)
	return keys, nil
}

func (s *Spindle) pdsOf(ctx context.Context, did syntax.DID) (knotclient.Pds, error) {
	ident, err := s.res.ResolveIdent(ctx, did.String())
	if err != nil {
		return knotclient.Pds{}, fmt.Errorf("resolving %s: %w", did, err)
	}
	pds, ok := knotclient.PdsAt(ident.PDSEndpoint())
	if !ok {
		return knotclient.Pds{}, fmt.Errorf("%s has no usable pds endpoint", did)
	}
	return pds, nil
}
