package xrpc

import (
	"context"
	"errors"
	"fmt"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
)

// reads the knot, not the stored copy, so a revoked collaborator loses access right away
func (x *Xrpc) secretsCheck(ctx context.Context, actor syntax.DID, stored *db.Repo, _ bool) (bool, error) {
	repo := stored.RepoDid
	knot, err := x.Knots.KnotOf(ctx, repo)
	if err != nil {
		return false, fmt.Errorf("finding the knot of %s: %w", repo, err)
	}
	var manifest org_tangled.RepoManifest
	if err := x.Knots.GetRecord(ctx, knot, repo, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, &manifest); err != nil {
		if errors.Is(err, knotclient.ErrNotFound) {
			return false, nil
		}
		return false, fmt.Errorf("reading manifest of %s: %w", repo, err)
	}
	if manifest.Declaration != nil && manifest.Declaration.Owner == actor.String() {
		return true, nil
	}
	err = x.Knots.GetRecord(ctx, knot, repo, org_tangled.GraphCollaboratorNSID, actor.String(), nil)
	if errors.Is(err, knotclient.ErrNotFound) {
		return false, nil
	}
	if err != nil {
		return false, fmt.Errorf("reading collaborator %s of %s: %w", actor, repo, err)
	}
	return true, nil
}
