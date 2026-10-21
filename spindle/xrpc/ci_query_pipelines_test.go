package xrpc

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"testing"

	"tangled.org/core/api/tangled"
	"tangled.org/core/spindle/models"
)

func TestLegacyQueryPipelinesCapsThePageSize(t *testing.T) {
	x, _, repo := newOrgPipelineXrpc(t)
	const total = 300
	for i := range total {
		sha := fmt.Sprintf("%040d", i)
		err := x.Db.CreatePipeline(&models.PipelineRecord{
			ID:        models.PipelineId(fmt.Sprintf("legacy%04d", i)),
			RepoDID:   repo,
			Commit:    sha,
			CreatedAt: "2026-01-01T00:00:00Z",
			Trigger:   models.PipelineTrigger{Kind: "push", Push: &models.PipelinePushTrigger{Ref: "refs/heads/main", NewCommit: sha}},
		})
		if err != nil {
			t.Fatal(err)
		}
	}

	w := httptest.NewRecorder()
	x.HandleCiQueryPipelines(w, httptest.NewRequest(http.MethodGet, "/?repo="+repo+"&limit=100000", nil))
	var out tangled.CiQueryPipelines_Output
	if w.Code != http.StatusOK || json.Unmarshal(w.Body.Bytes(), &out) != nil {
		t.Fatalf("response = %d: %.200s", w.Code, w.Body.String())
	}
	if len(out.Pipelines) > 250 {
		t.Fatalf("limit=100000 returned %d pipelines, want at most 250", len(out.Pipelines))
	}
	if out.Cursor == nil {
		t.Fatalf("a capped page of %d out of %d pipelines came with no cursor", len(out.Pipelines), total+1)
	}
}
