package repoaccess

import (
	"context"
	"strconv"

	"github.com/bluesky-social/indigo/atproto/syntax"
)

type leaseRenewalKey struct{}

func leaseRenewal(ctx context.Context) context.Context {
	return context.WithValue(WithRenewal(ctx), leaseRenewalKey{}, true)
}

func (a *Access) renewAuthority(ctx context.Context, did, actor syntax.DID, member bool) (scope, error) {
	key := did.String() + " " + actor.String() + " " + strconv.FormatBool(member)
	results := a.renewals.DoChan(key, func() (any, error) {
		return a.observe(context.WithoutCancel(ctx), did, actor, member, true, true)
	})
	select {
	case <-ctx.Done():
		return scope{}, ErrAuthorityUnavailable
	case result := <-results:
		if result.Err != nil {
			return scope{}, result.Err
		}
		s := result.Val.(scope)
		s.access = a
		return s, nil
	}
}
