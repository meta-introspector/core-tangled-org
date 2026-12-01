package xrpc

import (
	"context"
	"database/sql"
	"errors"
	"io"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/mattn/go-sqlite3"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

func TestDeniedRepoRoutesNeverTouchProtectedResources(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	if err := f.d.DeclareRepo(f.repoDid, f.ownerDid); err != nil {
		t.Fatal(err)
	}
	effects := &deniedRouteEffects{}
	f.x.Trigger = effects
	f.x.Vault = effects
	f.x.ArtifactReader = effects
	f.x.Repos = effects
	router, sign := strangerRouter(t, f)
	effects.observeSQL(t, f.d.DB)

	const absent = syntax.DID("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz")
	classes := privacyClasses()
	for _, route := range walkRoutes(t, router) {
		class := classes[route.nsid]
		switch route.nsid {
		case org_tangled.CiGetPipelineNSID, org_tangled.CiSubscribePipelineLogsNSID:
			class.query = "&pipeline=3lzzzzzzzzzzz&workflows=ci.yaml"
		case org_tangled.CiGetWorkflowDefinitionNSID:
			class.query = "&workflow=ci.yaml"
		}
		if class.kind != privateRead && class.kind != repoPrincipal && route.nsid != org_tangled.CiDeclareRepoNSID {
			continue
		}
		t.Run(route.nsid, func(t *testing.T) {
			effects.calls = nil
			want := f.answerAs(t, router, sign, route, class, absent)
			got := f.answerAs(t, router, sign, route, class, f.repoDid)
			if !strings.HasPrefix(want, "404 ") || got != want {
				t.Errorf("private: %s; missing: %s", got, want)
			}
			if len(effects.calls) > 0 {
				t.Errorf("denied request reached %q", effects.calls)
			}
		})
	}
}

type deniedRouteEffects struct{ calls []string }

func (s *deniedRouteEffects) record(name string) error {
	s.calls = append(s.calls, name)
	return errors.New("unexpected protected operation: " + name)
}

func (s *deniedRouteEffects) observeSQL(t *testing.T, d *sql.DB) {
	t.Helper()
	d.SetMaxOpenConns(1)
	conn, err := d.Conn(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	if err := conn.Raw(func(raw any) error {
		raw.(*sqlite3.SQLiteConn).RegisterAuthorizer(func(op int, table, _, _ string) int {
			switch op {
			case sqlite3.SQLITE_READ:
				switch table {
				case "repos", "repo_collaborators", "instance_allowlist", "bans", "declared_repos", "private_repos", "wipes", "sqlite_master":
					return sqlite3.SQLITE_OK
				}
				_ = s.record("read table " + table)
			case sqlite3.SQLITE_INSERT, sqlite3.SQLITE_DELETE, sqlite3.SQLITE_UPDATE:
				_ = s.record("mutate table " + table)
			}
			return sqlite3.SQLITE_OK
		})
		return nil
	}); err != nil {
		t.Fatal(err)
	}
}

func (s *deniedRouteEffects) RefreshRepo(context.Context, syntax.DID) error {
	return s.record("enrollment refresh")
}
func (s *deniedRouteEffects) TriggerManual(context.Context, syntax.DID, syntax.DID, string, string, []string, []*workflow.TriggerPair) (models.PipelineId, error) {
	return "", s.record("dispatch manual run")
}
func (s *deniedRouteEffects) ApprovePipeline(context.Context, syntax.DID, models.PipelineId) error {
	return s.record("dispatch approved pipeline")
}
func (s *deniedRouteEffects) RetryPipeline(context.Context, syntax.DID, syntax.DID, models.PipelineId, []string) (models.PipelineId, error) {
	return "", s.record("dispatch retry")
}
func (s *deniedRouteEffects) ListWorkflowDefinitions(context.Context, syntax.DID, string) ([]*models.WorkflowDefinition, error) {
	return nil, s.record("workflow definitions")
}
func (s *deniedRouteEffects) Open(context.Context, string) (io.ReadCloser, error) {
	return nil, s.record("open artifact")
}
func (s *deniedRouteEffects) AddSecret(context.Context, secrets.UnlockedSecret) error {
	return s.record("vault add")
}
func (s *deniedRouteEffects) RemoveSecret(context.Context, secrets.Secret[any]) error {
	return s.record("vault remove")
}
func (s *deniedRouteEffects) RemoveAllSecrets(context.Context, secrets.RepoIdentifier) error {
	return s.record("vault clear")
}
func (s *deniedRouteEffects) GetSecretsLocked(context.Context, secrets.RepoIdentifier) ([]secrets.LockedSecret, error) {
	return nil, s.record("vault list")
}
func (s *deniedRouteEffects) GetSecretsUnlocked(context.Context, secrets.RepoIdentifier) ([]secrets.UnlockedSecret, error) {
	return nil, s.record("vault unlock")
}
