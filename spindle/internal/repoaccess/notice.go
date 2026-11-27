package repoaccess

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"slices"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/xrpc/serviceauth"
)

type KnotNotice struct {
	access *Access
	knot   knotclient.Knot
	did    syntax.DID
	push   org_tangled.EventPush
	until  time.Time
}

func (a *Access) KnotNotice(ctx context.Context, did syntax.DID, token serviceauth.Verified, push *org_tangled.EventPush) (KnotNotice, error) {
	issuer := token.Issuer()
	if a == nil || a.knots == nil || issuer.Method() != "web" || token.Delegated() ||
		token.Audience() != a.server.Did() || token.Method() != org_tangled.EventNotifyEventNSID ||
		!a.now().Before(token.ExpiresAt()) || push == nil || push.Repo != did.String() || push.Actor == nil {
		return KnotNotice{}, ErrRefused
	}
	if _, err := syntax.ParseDID(*push.Actor); err != nil {
		return KnotNotice{}, ErrRefused
	}
	ctx, cancel := context.WithTimeout(ctx, observationLimit)
	defer cancel()
	knot, err := a.knots.AuthorityKnot(ctx, did)
	if err == nil && knot.Did != issuer {
		knot, err = a.knots.KnotOfFresh(ctx, did)
	}
	if err != nil {
		return KnotNotice{}, authorityFailure(err)
	}
	if knot.Did != issuer || !a.now().Before(token.ExpiresAt()) {
		return KnotNotice{}, ErrRefused
	}
	n := KnotNotice{access: a, did: did, knot: knot, push: *push, until: token.ExpiresAt()}
	actor := *push.Actor
	n.push.Actor = &actor
	n.push.PushOptions = slices.Clone(push.PushOptions)
	return n, nil
}

func (n KnotNotice) Valid() bool           { return n.access != nil && n.access.now().Before(n.until) }
func (n KnotNotice) Knot() knotclient.Knot { return n.knot }
func (n KnotNotice) Repo() syntax.DID      { return n.did }

func (n KnotNotice) Push() *org_tangled.EventPush {
	push := n.push
	if push.Actor != nil {
		actor := *push.Actor
		push.Actor = &actor
	}
	push.PushOptions = slices.Clone(push.PushOptions)
	return &push
}

func (n KnotNotice) EventKey() string {
	data, _ := json.Marshal(n.push)
	digest := sha256.Sum256(data)
	return n.knot.Did.String() + " " + hex.EncodeToString(digest[:])
}

func (n KnotNotice) Run(ctx context.Context) (RunGrant, error) {
	if !n.Valid() {
		return RunGrant{}, ErrRefused
	}
	grant, err := n.access.admitRun(ctx, n.did, syntax.DID(*n.push.Actor), "", false)
	if err != nil {
		return RunGrant{}, err
	}
	if !n.Valid() || grant.Repo().Knot != n.knot.Host {
		return RunGrant{}, ErrRefused
	}
	return grant, nil
}
