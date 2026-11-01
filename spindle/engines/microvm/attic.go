//go:build linux

package microvm

import (
	"fmt"
	"log/slog"
	"slices"

	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/nixcache"
	"tangled.org/core/spindle/quota"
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

func (e *Engine) operatorReadURLs(wf *models.Workflow) (urls []string, atticURL string, err error) {
	urls = slices.Clone(e.cfg.NixCache.ReadURLs)
	grant := e.atticGrant(wf)
	if grant == nil {
		return urls, "", nil
	}
	atticURL, err = nixcache.ReadURL(e.cfg.NixCache.AtticURL, grant.Cache, grant.PullToken)
	if err != nil {
		return urls, "", fmt.Errorf("attic read url: %w", err)
	}
	return append(urls, atticURL), atticURL, nil
}

func (e *Engine) newNixUseBatcher(wf *models.Workflow, store quota.ReservationStore, logger *slog.Logger) *nixcache.UseBatcher {
	grant := e.atticGrant(wf)
	recorder, ok := store.(quota.NixUseRecorder)
	if grant == nil || !ok {
		return nil
	}
	return nixcache.NewUseBatcher(grant.Cache, recorder.RecordNixUse, logger)
}

func trackAtticUse(upstreams []SubstituterUpstream, atticURL string, batcher *nixcache.UseBatcher) {
	if batcher == nil || atticURL == "" {
		return
	}
	for i := range upstreams {
		if !upstreams[i].guarded && upstreams[i].url.String() == atticURL {
			upstreams[i].onHit = batcher.Add
		}
	}
}

func (e *Engine) guestTrustedPublicKeys(wf *models.Workflow, state *workflowState) []string {
	keys := slices.Clone(e.cfg.NixCache.TrustedPublicKeys)
	if grant := e.atticGrant(wf); grant != nil {
		keys = append(keys, grant.PublicKey)
	}
	return append(keys, state.SubstituterTrustedPublicKeys...)
}
