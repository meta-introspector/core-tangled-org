package xrpc

import (
	"log/slog"
	"maps"
	"net/http"
	"net/http/httptest"
	"net/url"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"pgregory.net/rapid"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/pbt"
	"tangled.org/core/xrpc/serviceauth"
)

func TestDeniedPrivateLogSelectorsLookMissing(t *testing.T) {
	const logs = org_tangled.CiSubscribePipelineLogsNSID
	const absentRepo = "did:plc:absentlogrepo"
	const absentWorkflow = "absent.yml"
	x, pipeline, repo := newOrgPipelineXrpc(t)
	x.Logger = slog.New(slog.DiscardHandler)
	if err := x.Db.SetRepoPrivate(syntax.DID(repo), true); err != nil {
		t.Fatal(err)
	}
	key, dir := newKeyDirectory(t, syntax.DID(repo))
	x.ServiceAuth = serviceauth.NewServiceAuth(x.Logger, dir, bannedTestAudience)
	sign := func(method syntax.NSID) string {
		t.Helper()
		token, err := auth.SignServiceAuth(syntax.DID(repo), bannedTestAudience, time.Minute, &method, key)
		if err != nil {
			t.Fatal(err)
		}
		return token
	}
	logToken := sign(logs)
	pipelineToken := sign(org_tangled.CiGetPipelineNSID)
	router := x.Router()

	pbt.Check(t, 100, func(t *rapid.T) {
		workflows := rapid.SliceOfN(rapid.SampledFrom([]string{"ci.yml", absentWorkflow}), 0, 8).Draw(t, "workflows")
		request := func(repo, token string) *httptest.ResponseRecorder {
			q := url.Values{"repo": {repo}, "pipeline": {pipeline.String()}, "workflows": workflows}
			r := httptest.NewRequest(http.MethodGet, "/"+logs+"?"+q.Encode(), nil)
			if token != "" {
				r.Header.Set("Authorization", "Bearer "+token)
			}
			w := httptest.NewRecorder()
			router.ServeHTTP(w, r)
			return w
		}

		for _, denied := range []struct{ name, token string }{
			{"no token", ""},
			{"get-pipeline token", pipelineToken},
		} {
			want := request(absentRepo, denied.token)
			if want.Code != http.StatusNotFound || !strings.Contains(want.Body.String(), "PipelineNotFound") {
				t.Fatalf("missing logs returned %d %q, want 404 PipelineNotFound", want.Code, want.Body)
			}
			got := request(repo, denied.token)
			if got.Code != want.Code ||
				!maps.EqualFunc(got.Header(), want.Header(), slices.Equal[[]string]) ||
				got.Body.String() != want.Body.String() {
				t.Fatalf("%s: private logs returned %d %v %q, missing returned %d %v %q",
					denied.name, got.Code, got.Header(), got.Body, want.Code, want.Header(), want.Body)
			}
		}

		allowed := request(repo, logToken)
		if slices.Contains(workflows, absentWorkflow) {
			if allowed.Code != http.StatusNotFound || !strings.Contains(allowed.Body.String(), "WorkflowNotFound") {
				t.Fatalf("authorized logs returned %d %q, want 404 WorkflowNotFound", allowed.Code, allowed.Body)
			}
		} else if allowed.Code != http.StatusBadRequest || allowed.Header().Get("Sec-WebSocket-Version") != "13" {
			t.Fatalf("authorized logs returned %d %v %q, want a 400 from the websocket upgrader",
				allowed.Code, allowed.Header(), allowed.Body)
		}
	})
}
