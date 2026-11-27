package xrpc

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/golang-jwt/jwt/v5"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
	"tangled.org/core/xrpc/serviceauth"
)

func TestHeldPrivateReadTokenLosesAccessOnRevocation(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	repo := f.repoDid.String()
	const id = models.PipelineId("old-run")
	createTestPipeline(t, f.d, id, workflow.PipelineSpec{
		TriggerMetadata: &workflow.TriggerMetadata{Kind: "push", Repo: &workflow.TriggerRepo{Knot: "knot.test", RepoDid: &repo},
			Push: &workflow.PushTriggerData{NewSha: strings.Repeat("1", 40), Ref: "refs/heads/main"}},
		Workflows: []*workflow.WorkflowSpec{{Name: "ci.yml"}},
	})
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	key, dir := newKeyDirectory(t, f.repoDid)
	f.x.ServiceAuth = serviceauth.NewServiceAuth(f.x.Logger, dir, bannedTestAudience)
	route := org_tangled.CiGetPipelineNSID
	claims := jwt.MapClaims{"iss": repo, "aud": bannedTestAudience, "lxm": route, "iat": time.Now().Unix(), "exp": time.Now().Add(time.Minute).Unix(), "act": map[string]string{"sub": f.pusherDid.String()}}
	token, err := jwt.NewWithClaims(jwt.GetSigningMethod("ES256"), claims).SignedString(key)
	if err != nil {
		t.Fatal(err)
	}
	router := f.x.Router()
	read := func(repo string) *httptest.ResponseRecorder {
		r := httptest.NewRequest(http.MethodGet, "/"+route+"?repo="+repo+"&pipeline="+id.String(), nil)
		r.Header.Set("Authorization", "Bearer "+token)
		w := httptest.NewRecorder()
		router.ServeHTTP(w, r)
		return w
	}
	if got := read(repo); got.Code != http.StatusOK {
		t.Fatalf("before revocation: %d %s", got.Code, got.Body)
	}
	delete(f.knot.collaborators, f.pusherDid)
	got, missing := read(repo), read("did:plc:missing")
	if missing.Code != http.StatusNotFound || !sameRouteResponse(got, missing) {
		t.Fatalf("held token after revocation: %d %s; missing: %d %s", got.Code, got.Body, missing.Code, missing.Body)
	}
}
