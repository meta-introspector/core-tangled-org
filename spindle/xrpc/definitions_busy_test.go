package xrpc

import (
	"context"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/tangled"
	"tangled.org/core/spindle/models"
)

type busyTrigger struct{ mockTrigger }

func (*busyTrigger) ListWorkflowDefinitions(context.Context, syntax.DID, string) ([]*models.WorkflowDefinition, error) {
	return nil, ErrDefinitionsBusy
}

func (*busyTrigger) DescribeWorkflowDefinition(context.Context, syntax.DID, string, syntax.DID) (*tangled.CiDescribeWorkflowDefinition_Output, error) {
	return nil, ErrDefinitionsBusy
}

func TestBusyDefinitionReadsAnswer429(t *testing.T) {
	x, _, repo := newOrgPipelineXrpc(t)
	x.Trigger = &busyTrigger{}

	for name, call := range map[string]func(http.ResponseWriter, *http.Request){
		"list":     x.handleOrgTangledCiListWorkflowDefinitions,
		"get":      x.handleOrgTangledCiGetWorkflowDefinition,
		"describe": x.DescribeWorkflowDefinition,
	} {
		w := httptest.NewRecorder()
		call(w, httptest.NewRequest(http.MethodGet, "/?repo="+repo+"&workflow=ci.yml&sha="+strings.Repeat("a", 40), nil))
		if w.Code != http.StatusTooManyRequests {
			t.Errorf("%s answered %d (%s) for a busy repo, want 429", name, w.Code, w.Body.String())
		}
	}
}
