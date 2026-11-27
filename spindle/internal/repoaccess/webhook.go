package repoaccess

import (
	"context"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/models"
)

func (a *Access) DeliveryWebhook(ctx context.Context, did, owner syntax.DID, knot string, private bool, id int64) (*models.Webhook, error) {
	s, err := a.authority(ctx, did, "", false)
	if err != nil || !a.admitted(s.repo.Owner) || !a.now().Before(s.until) || private != s.private ||
		(owner != "" && owner != s.repo.Owner) || (knot != "" && knot != s.repo.Knot) {
		return nil, ErrRefused
	}
	hook, err := a.db.GetWebhook(id)
	if err != nil || hook.RepoDid != did {
		return nil, ErrRefused
	}
	return hook, nil
}
