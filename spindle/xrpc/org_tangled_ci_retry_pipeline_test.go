package xrpc

import (
	"encoding/json"
	"fmt"
	"net/http"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/models"
)

func TestRetryPipeline(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	trigger := f.x.Trigger.(*mockTrigger)
	if err := f.x.Db.CreatePipeline(&models.PipelineRecord{ID: "mine", RepoDID: f.repoDid.String()}); err != nil {
		t.Fatal(err)
	}
	if err := f.x.Db.CreatePipeline(&models.PipelineRecord{ID: "theirs", RepoDID: f.otherDid.String()}); err != nil {
		t.Fatal(err)
	}
	retry := func(actor syntax.DID, pipeline string) (int, string) {
		body, _ := json.Marshal(org_tangled.CiRetryPipeline_Input{Repo: f.repoDid.String(), Pipeline: pipeline})
		w := f.call(f.x.handleOrgTangledCiRetryPipeline, http.MethodPost, "/"+org_tangled.CiRetryPipelineNSID, actor, body)
		return w.Code, w.Body.String()
	}

	code, body := retry(f.pusherDid, "mine")
	var out org_tangled.CiRetryPipeline_Output
	if err := json.Unmarshal([]byte(body), &out); err != nil || code != http.StatusOK || out.Pipeline != "retried" {
		t.Fatalf("pusher retry = %d %s, want 200 with the new pipeline", code, body)
	}
	if trigger.retried != "mine" || trigger.actor != f.pusherDid {
		t.Fatalf("retried %q as %s, want mine as %s", trigger.retried, trigger.actor, f.pusherDid)
	}
	trigger.retried = ""
	if code, _ := retry(f.pusherDid, "missing"); code != http.StatusNotFound {
		t.Errorf("retrying a missing pipeline = %d, want 404", code)
	}
	theirsCode, theirs := retry(f.pusherDid, "theirs")
	missingCode, missing := retry(f.pusherDid, "missing")
	if theirsCode != missingCode || theirs != missing {
		t.Errorf("retrying another repo's pipeline = %d %s, want what a made-up id gets: %d %s", theirsCode, theirs, missingCode, missing)
	}
	if code, _ := retry(syntax.DID("did:plc:stranger"), "mine"); code != http.StatusForbidden {
		t.Errorf("retrying without push access = %d, want 403", code)
	}
	if trigger.retried != "" {
		t.Fatalf("a refused retry still retried %q", trigger.retried)
	}

	trigger.err = fmt.Errorf("retrying: %w", ErrNotRetryable)
	if code, body := retry(f.pusherDid, "mine"); code != http.StatusBadRequest || !strings.Contains(body, "PipelineNotRetryable") {
		t.Fatalf("retrying an unretryable pipeline = %d %s, want 400 PipelineNotRetryable", code, body)
	}
}
