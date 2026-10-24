package xrpc

import (
	"net/http"
	"net/http/httptest"
	"testing"

	"tangled.org/core/api/org_tangled"
)

func TestOnlyTheOrgPipelineRoutesAreServed(t *testing.T) {
	router := corsRouter()
	legacy := "sh" + ".tangled."
	for _, name := range []string{
		"ci.triggerPipeline", "ci.cancelPipeline", "ci.describeWorkflowDefinition",
		"ci.subscribePipelineLogs", "ci.queryPipelines", "ci.getPipeline", "owner",
	} {
		for _, method := range []string{http.MethodGet, http.MethodPost} {
			rec := httptest.NewRecorder()
			router.ServeHTTP(rec, httptest.NewRequest(method, "/"+legacy+name, nil))
			if rec.Code != http.StatusNotFound {
				t.Errorf("%s %s answered %d, want 404", method, legacy+name, rec.Code)
			}
		}
	}

	// replaced by a manual event on notifyEvent
	for _, method := range []string{http.MethodGet, http.MethodPost} {
		rec := httptest.NewRecorder()
		router.ServeHTTP(rec, httptest.NewRequest(method, "/"+org_tangled.CiTriggerPipelineNSID, nil))
		if rec.Code != http.StatusNotFound {
			t.Errorf("%s %s answered %d, want 404", method, org_tangled.CiTriggerPipelineNSID, rec.Code)
		}
	}

	for _, nsid := range []string{org_tangled.EventNotifyEventNSID, org_tangled.CiCancelPipelineNSID} {
		rec := httptest.NewRecorder()
		router.ServeHTTP(rec, httptest.NewRequest(http.MethodPost, "/"+nsid, nil))
		if rec.Code != http.StatusUnauthorized && rec.Code != http.StatusForbidden {
			t.Errorf("unsigned POST %s answered %d, want the auth middleware to refuse it", nsid, rec.Code)
		}
	}
}
