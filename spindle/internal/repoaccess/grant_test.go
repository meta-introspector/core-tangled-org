package repoaccess

import (
	"context"
	"errors"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

func TestTriggerRejectsZeroExpiredAndWrongMethodGrants(t *testing.T) {
	now := time.Now()
	calls := 0
	a := New(nil, nil, config.Server{}, nil, func() time.Time { return now }).WithOperations(Operations{Trigger: func(context.Context, syntax.DID, db.Repo, string, string, []string, []*workflow.TriggerPair) (models.PipelineId, error) {
		calls++
		return "pipeline", nil
	}})
	withScope := func(method syntax.NSID, until time.Time) PushGrant {
		return PushGrant{scope: scope{access: a, repo: db.Repo{RepoDid: "did:plc:repo"}, method: method, until: until}}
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
