package knotclient

import (
	"context"
	"errors"
	"slices"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
)

const repoFactTTL = 30 * time.Second

type repoFactKey struct {
	knot Knot
	repo syntax.DID
}

type collaboratorKey struct {
	repoFactKey
	actor syntax.DID
}

type repoFact[T any] struct {
	value T
	until time.Time
}

func (c *Client) IsPrivateMember(ctx context.Context, repo, actor syntax.DID) (bool, error) {
	knot, err := c.KnotOf(ctx, repo)
	if err != nil {
		return false, err
	}
	key := repoFactKey{knot, repo}
	owner, err := c.privateRepoOwner(ctx, key)
	if err != nil {
		return false, err
	}
	if actor == owner {
		return true, nil
	}
	return c.hasCollaborator(ctx, key, actor)
}

func (c *Client) PrivateRepoOwner(ctx context.Context, repo syntax.DID) (syntax.DID, error) {
	knot, err := c.KnotOf(ctx, repo)
	if err != nil {
		return "", err
	}
	return c.privateRepoOwner(ctx, repoFactKey{knot, repo})
}

func (c *Client) privateRepoOwner(ctx context.Context, key repoFactKey) (syntax.DID, error) {
	now := time.Now()
	if answer, ok := c.owners.Get(key); ok && now.Before(answer.until) {
		return answer.value, nil
	}
	var manifest org_tangled.RepoManifest
	if err := c.GetRecord(ctx, key.knot, key.repo, org_tangled.RepoManifestNSID, ManifestRkey, &manifest); err != nil {
		return "", err
	}
	if c.signer != nil && (manifest.Spindle == nil || *manifest.Spindle != c.signer.DID().String()) {
		return "", ErrNotFound
	}
	if manifest.Declaration == nil {
		return "", errors.New("knot returned no repo declaration")
	}
	owner, err := syntax.ParseDID(manifest.Declaration.Owner)
	if err != nil {
		return "", err
	}
	c.owners.Add(key, repoFact[syntax.DID]{owner, now.Add(repoFactTTL)})
	return owner, nil
}

func (c *Client) CollaboratorRoster(ctx context.Context, repo syntax.DID) ([]string, error) {
	knot, err := c.KnotOf(ctx, repo)
	if err != nil {
		return nil, err
	}
	key := repoFactKey{knot, repo}
	now := time.Now()
	if answer, ok := c.rosters.Get(key); ok && now.Before(answer.until) {
		return slices.Clone(answer.value), nil
	}
	keys, err := c.ListRecordKeys(ctx, knot, repo, org_tangled.GraphCollaboratorNSID)
	if err != nil {
		return nil, err
	}
	keys = slices.DeleteFunc(keys, func(key string) bool { _, err := syntax.ParseDID(key); return err != nil })
	slices.Sort(keys)
	size := 0
	for _, key := range keys {
		size += len(key)
	}
	if size <= 64<<10 {
		c.rosters.Add(key, repoFact[[]string]{slices.Clone(keys), now.Add(repoFactTTL)})
	}
	return keys, nil
}

func (c *Client) hasCollaborator(ctx context.Context, repo repoFactKey, actor syntax.DID) (bool, error) {
	key := collaboratorKey{repo, actor}
	now := time.Now()
	if answer, ok := c.collaborators.Get(key); ok && now.Before(answer.until) {
		return answer.value, nil
	}
	var record *org_tangled.GraphCollaborator
	err := c.GetRecord(ctx, repo.knot, repo.repo, org_tangled.GraphCollaboratorNSID, actor.String(), &record)
	if err != nil && !errors.Is(err, ErrNotFound) {
		return false, err
	}
	if err == nil && record == nil {
		return false, errors.New("knot returned no collaborator record")
	}
	allowed := err == nil
	c.collaborators.Add(key, repoFact[bool]{allowed, now.Add(repoFactTTL)})
	return allowed, nil
}
