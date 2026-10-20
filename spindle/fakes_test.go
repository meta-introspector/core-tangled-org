package spindle

import (
	"context"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/secrets"
)

func manifestRecord(owner syntax.DID, name, spindle string) org_tangled.RepoManifest {
	m := org_tangled.RepoManifest{
		LexiconTypeID: org_tangled.RepoManifestNSID,
		CreatedAt:     "2026-01-01T00:00:00Z",
		Declaration:   &org_tangled.RepoManifest_Declaration{Owner: owner.String(), Name: name},
	}
	if spindle != "" {
		m.Spindle = &spindle
	}
	return m
}

func repoRows(t *testing.T, s *Spindle, repo syntax.DID) []db.Repo {
	t.Helper()
	rows, err := s.db.ReposByDid(repo)
	if err != nil {
		t.Fatal(err)
	}
	return rows
}

func isCollaborator(t *testing.T, s *Spindle, repo, who syntax.DID) bool {
	t.Helper()
	ok, err := s.e.IsRepoCollaborator(who.String(), rbac.ThisServer, repo.String())
	if err != nil {
		t.Fatal(err)
	}
	return ok
}

func secretCount(t *testing.T, s *Spindle, repo syntax.DID) int {
	t.Helper()
	got, err := s.vault.GetSecretsUnlocked(context.Background(), secrets.RepoIdentifier(repo.String()))
	if err != nil {
		t.Fatal(err)
	}
	return len(got)
}

func addTestSecret(t *testing.T, s *Spindle, repo syntax.DID) {
	t.Helper()
	mustAddSecret(t, s.vault, repo.String(), "api_key", "v", time.Now(), testOwner.String())
}
