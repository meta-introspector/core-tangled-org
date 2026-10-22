package xrpc

import (
	"context"
	"net/http"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

type pausedTrigger struct{ mockTrigger }

func (pausedTrigger) TriggerManual(context.Context, syntax.DID, syntax.DID, string, string, []string, syntax.DID, PullContext, []*workflow.TriggerPair) (models.PipelineId, error) {
	return "", ErrOwnerPaused
}

func TestTriggerOfAPausedOwnerIs403OwnerPaused(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	f.x.Trigger = &pausedTrigger{}

	w := f.call(f.x.handleOrgTangledCiTriggerPipeline, http.MethodPost, "/"+org_tangled.CiTriggerPipelineNSID, f.repoDid, triggerInput(f.repoDid))
	if w.Code != http.StatusForbidden || !strings.Contains(w.Body.String(), "OwnerPaused") {
		t.Fatalf("status = %d, want 403 OwnerPaused: %s", w.Code, w.Body.String())
	}
}
