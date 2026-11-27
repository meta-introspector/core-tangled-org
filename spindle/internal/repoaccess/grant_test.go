package repoaccess

import (
	"context"
	"errors"
	"path/filepath"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

func projectedTestRepo(t *testing.T) (*db.DB, db.Repo) {
	t.Helper()
	d, err := db.Make(context.Background(), filepath.Join(t.TempDir(), "scope.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { d.Close() })
	repo := db.Repo{RepoDid: "did:plc:repo", Owner: "did:plc:owner", Rkey: "repo", Knot: "knot.test"}
	if err := d.AddRepo(repo); err != nil {
		t.Fatal(err)
	}
	if err := d.ConfirmPublicRepo(repo); err != nil {
		t.Fatal(err)
	}
	return d, repo
}

func TestTriggerRejectsZeroExpiredAndWrongMethodGrants(t *testing.T) {
	d, repo := projectedTestRepo(t)
	now := time.Now()
	calls := 0
	a := New(d, nil, config.Server{Admission: config.AdmissionOpen}, nil, func() time.Time { return now }).WithOperations(Operations{Trigger: func(context.Context, syntax.DID, db.Repo, string, string, []string, []*workflow.TriggerPair) (models.PipelineId, error) {
		calls++
		return "pipeline", nil
	}})
	withScope := func(method syntax.NSID, until time.Time) PushGrant {
		return PushGrant{scope: scope{access: a, repo: repo, actor: repo.Owner, member: true, method: method, until: until}}
	}
	bad := []PushGrant{{}, withScope(org_tangled.CiRetryPipelineNSID, now.Add(time.Minute)), withScope(org_tangled.EventNotifyEventNSID, now)}
	for i, g := range bad {
		if _, err := a.Trigger(context.Background(), g, "", "", nil, nil); !errors.Is(err, ErrRefused) {
			t.Errorf("grant %d: %v", i, err)
		}
	}
	if calls != 0 {
		t.Fatalf("invalid grants reached dispatch %d times", calls)
	}
	if got, err := a.Trigger(context.Background(), withScope(org_tangled.EventNotifyEventNSID, now.Add(time.Minute)), "", "", nil, nil); err != nil || got != "pipeline" || calls != 1 {
		t.Fatalf("valid grant: %s %v; dispatches %d", got, err, calls)
	}
}

func TestBanRevokesHeldPushGrant(t *testing.T) {
	d, repo := projectedTestRepo(t)
	ctx := context.Background()
	member := syntax.DID("did:plc:collaborator")
	if err := d.AddKnotCollaborator(repo.RepoDid, member); err != nil {
		t.Fatal(err)
	}
	calls := 0
	a := New(d, nil, config.Server{Admission: config.AdmissionOpen}, nil, nil).WithOperations(Operations{Trigger: func(context.Context, syntax.DID, db.Repo, string, string, []string, []*workflow.TriggerPair) (models.PipelineId, error) {
		calls++
		return "pipeline", nil
	}})
	g := PushGrant{scope: scope{access: a, repo: repo, actor: member, member: true, method: org_tangled.EventNotifyEventNSID, until: time.Now().Add(time.Minute)}}
	if _, err := a.Trigger(ctx, g, "", "", nil, nil); err != nil || calls != 1 {
		t.Fatalf("before collaborator ban: %d calls, %v", calls, err)
	}
	if err := d.PutBan(db.BanEntry{SubjectDid: member}); err != nil {
		t.Fatal(err)
	}
	if _, err := a.Trigger(ctx, g, "", "", nil, nil); !errors.Is(err, ErrRefused) || calls != 1 {
		t.Fatalf("held collaborator grant after ban: %d calls, %v", calls, err)
	}
}
