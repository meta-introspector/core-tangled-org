//go:build linux

package microvm

import (
	"fmt"
	"slices"

	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/nixcache"
)

func (e *Engine) atticGrant(wf *models.Workflow) *models.NixCacheGrant {
	if e.cfg.NixCache.AtticURL == "" {
		return nil
	}
	return wf.NixCache
}

func (e *Engine) atticPushGrant(wf *models.Workflow) *models.NixCacheGrant {
	grant := e.atticGrant(wf)
	if grant == nil || grant.PushToken == "" || !wf.TrustedSource {
		return nil
	}
	return grant
}

// operatorReadURLs are the unguarded read upstreams: the operator's and the run's own attic cache.
func (e *Engine) operatorReadURLs(wf *models.Workflow) ([]string, error) {
	urls := slices.Clone(e.cfg.NixCache.ReadURLs)
	grant := e.atticGrant(wf)
	if grant == nil {
		return urls, nil
	}
	atticURL, err := nixcache.ReadURL(e.cfg.NixCache.AtticURL, grant.Cache, grant.PullToken)
	if err != nil {
		return nil, fmt.Errorf("attic read url: %w", err)
	}
	return append(urls, atticURL), nil
}

func (e *Engine) guestTrustedPublicKeys(wf *models.Workflow, state *workflowState) []string {
	keys := slices.Clone(e.cfg.NixCache.TrustedPublicKeys)
	if grant := e.atticGrant(wf); grant != nil {
		keys = append(keys, grant.PublicKey)
	}
	return append(keys, state.SubstituterTrustedPublicKeys...)
}
