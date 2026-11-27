package repoaccess

import (
	"bytes"
	"context"
	"slices"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/models"
)

const debugKeyHolderCap = 20

type DebugGrant struct {
	scope   scope
	matches func(context.Context) (bool, error)
}

func (a *Access) DebugKey(ctx context.Context, did syntax.DID, key []byte, keysOf func(context.Context, syntax.DID) ([][]byte, error)) (DebugGrant, error) {
	return a.debugKey(ctx, models.DebugRun{Repo: did}, false, key, keysOf)
}

func (a *Access) DebugKeyForRun(ctx context.Context, run models.DebugRun, key []byte, keysOf func(context.Context, syntax.DID) ([][]byte, error)) (DebugGrant, error) {
	return a.debugKey(ctx, run, true, key, keysOf)
}

func (a *Access) debugKey(ctx context.Context, run models.DebugRun, fenced bool, key []byte, keysOf func(context.Context, syntax.DID) ([][]byte, error)) (DebugGrant, error) {
	did := run.Repo
	repo, err := a.db.GetRepoByDid(did)
	if err != nil {
		return DebugGrant{}, ErrRefused
	}
	private, err := a.db.IsRepoPrivate(did)
	if err != nil {
		return DebugGrant{}, ErrRefused
	}
	candidates := []string{repo.Owner.String()}
	if private {
		keys, err := a.knots.SomeRecordKeys(ctx, knotclient.Knot{Host: repo.Knot}, did, org_tangled.GraphCollaboratorNSID, debugKeyHolderCap)
		if err == nil {
			candidates = append(candidates, keys...)
		}
	} else {
		collaborators, err := a.db.ListKnotCollaboratorsByRepoDid(did)
		if err == nil {
			for _, c := range collaborators {
				candidates = append(candidates, c.Subject.String())
			}
		}
	}
	slices.Sort(candidates[1:])
	seen := make(map[syntax.DID]bool, debugKeyHolderCap)
	for _, candidate := range candidates {
		if len(seen) == debugKeyHolderCap || ctx.Err() != nil {
			break
		}
		actor, err := syntax.ParseDID(candidate)
		if err != nil || seen[actor] || !actorClear(a.db, actor) {
			continue
		}
		seen[actor] = true
		matches := func(ctx context.Context) (bool, error) {
			keys, err := keysOf(ctx, actor)
			if err != nil {
				return false, err
			}
			return slices.ContainsFunc(keys, func(k []byte) bool { return bytes.Equal(k, key) }), nil
		}
		if ok, _ := matches(ctx); !ok {
			continue
		}
		member, err := a.authority(ctx, did, actor, true)
		if err != nil || !a.admitted(member.repo.Owner) || !a.now().Before(member.until) {
			continue
		}
		if fenced && (run.Private != member.private || run.Private && run.Owner != member.repo.Owner) {
			return DebugGrant{}, ErrRefused
		}
		return DebugGrant{scope: member, matches: matches}, nil
	}
	return DebugGrant{}, ErrRefused
}

func (g DebugGrant) Renew(ctx context.Context) (time.Time, error) {
	s := g.scope
	if s.access == nil || g.matches == nil {
		return time.Time{}, ErrRefused
	}
	ok, err := g.matches(ctx)
	if err != nil {
		return time.Time{}, authorityFailure(err)
	}
	if !ok {
		return time.Time{}, ErrRefused
	}
	member, err := s.access.authority(leaseRenewal(ctx), s.repo.RepoDid, s.actor, true)
	if err != nil {
		return time.Time{}, err
	}
	if !s.access.admitted(member.repo.Owner) || !sameAuthority(s, member) || !s.access.now().Before(member.until) {
		return time.Time{}, ErrRefused
	}
	return member.until, nil
}
