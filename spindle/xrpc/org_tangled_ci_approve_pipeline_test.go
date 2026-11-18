package xrpc

import (
	"encoding/json"
	"fmt"
	"net/http"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
)

func TestApprovePipeline(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	trigger := f.x.Trigger.(*mockTrigger)
	if err := f.x.Db.CreatePipeline(&models.PipelineRecord{ID: "mine", RepoDID: f.repoDid.String()}); err != nil {
		t.Fatal(err)
	}
	if err := f.x.Db.CreatePipeline(&models.PipelineRecord{ID: "theirs", RepoDID: f.otherDid.String()}); err != nil {
		t.Fatal(err)
	}
	approve := func(actor syntax.DID, pipeline string) (int, string) {
		body, _ := json.Marshal(org_tangled.CiApprovePipeline_Input{Repo: f.repoDid.String(), Pipeline: pipeline})
		w := f.call(f.x.handleOrgTangledCiApprovePipeline, http.MethodPost, "/"+org_tangled.CiApprovePipelineNSID, actor, body)
		return w.Code, w.Body.String()
	}

	if code, _ := approve(f.pusherDid, "mine"); code != http.StatusOK || trigger.approved != "mine" {
		t.Fatalf("pusher approve = %d approved %q, want 200 mine", code, trigger.approved)
	}
	trigger.approved = ""
	if code, _ := approve(f.pusherDid, "missing"); code != http.StatusNotFound {
		t.Errorf("approving a missing pipeline = %d, want 404", code)
	}
	theirsCode, theirs := approve(f.pusherDid, "theirs")
	missingCode, missing := approve(f.pusherDid, "missing")
	if theirsCode != missingCode || theirs != missing {
		t.Errorf("approving another repo's pipeline = %d %s, want what a made-up id gets: %d %s", theirsCode, theirs, missingCode, missing)
	}
	if code, _ := approve(syntax.DID("did:plc:stranger"), "mine"); code != http.StatusForbidden {
		t.Errorf("approving without push access = %d, want 403", code)
	}
	if trigger.approved != "" {
		t.Fatalf("a refused approve still approved %q", trigger.approved)
	}

	trigger.err = fmt.Errorf("approving: %w", db.ErrNotBlocked)
	body, _ := json.Marshal(org_tangled.CiApprovePipeline_Input{Repo: f.repoDid.String(), Pipeline: "mine"})
	w := f.call(f.x.handleOrgTangledCiApprovePipeline, http.MethodPost, "/"+org_tangled.CiApprovePipelineNSID, f.pusherDid, body)
	if w.Code != http.StatusBadRequest || !strings.Contains(w.Body.String(), "PipelineNotBlocked") {
		t.Fatalf("approving a pipeline that isn't blocked = %d %s, want 400 PipelineNotBlocked", w.Code, w.Body.String())
	}
}
