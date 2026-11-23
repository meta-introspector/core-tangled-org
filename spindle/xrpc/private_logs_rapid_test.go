package xrpc

import (
	"log/slog"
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
	const limit = 100
	x, _, repo := newOrgPipelineXrpc(t)
	pipeline, names := seedWideLogPipeline(t, x, repo, limit+2)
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
		count := rapid.SampledFrom([]int{0, 1, limit - 1, limit, limit + 1, limit + 2}).Draw(t, "unique known names")
		workflows := rapid.Permutation(names).Draw(t, "order of known names")[:count:count]
		if count > 0 && rapid.Bool().Draw(t, "repeat a name") {
			workflows = append(workflows, workflows[0], workflows[0])
		}
		unknown := rapid.Bool().Draw(t, "include an unknown name")
		if unknown {
			i := rapid.IntRange(0, len(workflows)).Draw(t, "unknown name position")
			workflows = slices.Insert(workflows, i, absentWorkflow)
		}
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
			if !sameRouteResponse(got, want) {
				t.Fatalf("%s: private logs returned %d %v %q, missing returned %d %v %q",
					denied.name, got.Code, got.Header(), got.Body, want.Code, want.Header(), want.Body)
			}
		}

		allowed := request(repo, logToken)
		switch {
		case unknown:
			if allowed.Code != http.StatusNotFound || !strings.Contains(allowed.Body.String(), "WorkflowNotFound") || !strings.Contains(allowed.Body.String(), absentWorkflow) {
				t.Fatalf("authorized logs returned %d %q, want 404 WorkflowNotFound", allowed.Code, allowed.Body)
			}
		case count == 0 || count > limit:
			if allowed.Code != http.StatusBadRequest || !strings.Contains(allowed.Body.String(), "a stream follows at most 100 workflows") {
				t.Fatalf("authorized logs returned %d %q, want the workflow limit error", allowed.Code, allowed.Body)
			}
		default:
			if allowed.Code != http.StatusBadRequest || allowed.Header().Get("Sec-WebSocket-Version") != "13" {
				t.Fatalf("authorized logs returned %d %v %q, want a 400 from the websocket upgrader",
					allowed.Code, allowed.Header(), allowed.Body)
			}
		}
	})
}
