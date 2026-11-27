package spindle

import (
	"net/http"
	"net/http/httptest"
	"testing"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
)

func TestLegacyFosterRepoServesItsFirstRequest(t *testing.T) {
	env := newEnsureEnv(t)
	env.serve("repo")
	if err := env.s.db.AddRepo(db.Repo{RepoDid: testRepoDid, Owner: testOwner, Knot: env.knot.host(), Rkey: "repo"}); err != nil {
		t.Fatal(err)
	}
	foster := newFakeKnot(t)
	foster.put(testRepoDid, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, manifestRecord(testOwner, "repo", env.spindleDid()))
	env.knot.erase(testRepoDid, org_tangled.RepoManifestNSID, knotclient.ManifestRkey)
	env.s.cfg.Server.FosterKnot = foster.srv.URL
	router := env.s.XrpcRouter()
	req := httptest.NewRequest(http.MethodGet, "/"+org_tangled.CiQueryPipelinesNSID+"?repo="+testRepoDid.String(), nil)
	w := httptest.NewRecorder()
	router.ServeHTTP(w, req)
	if w.Code != http.StatusOK {
		t.Fatalf("legacy foster repo: %d %s", w.Code, w.Body)
	}
}
