package xrpc

import (
	"bytes"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
)

func TestDeclareRepo(t *testing.T) {
	const owner = syntax.DID("did:plc:owner")
	const repo = syntax.DID("did:plc:secret")
	d := newTestXrpcDB(t)
	knot, knots := newFakeSecretsKnot(t, owner, repo)
	refresher := &fakeRefresher{}
	x := &testXrpc{Db: d, Knots: knots, Repos: refresher}
	declare := func(who, did syntax.DID) *httptest.ResponseRecorder {
		body, _ := json.Marshal(org_tangled.CiDeclareRepo_Input{Repo: did.String()})
		req := withActor(httptest.NewRequest(http.MethodPost, "/"+org_tangled.CiDeclareRepoNSID, bytes.NewReader(body)), who)
		w := httptest.NewRecorder()
		x.handleOrgTangledCiDeclareRepo(w, req)
		return w
	}
	missing := declare(owner, "did:plc:missing")
	if !sameRouteResponse(declare("did:plc:other", repo), missing) {
		t.Fatal("declare disclosed a private repo to a stranger")
	}
	knot.down = true
	if !sameRouteResponse(declare(owner, repo), missing) {
		t.Fatal("declare disclosed a repo during a knot outage")
	}
	knot.down = false
	knot.spindle = "did:web:elsewhere.example"
	if !sameRouteResponse(declare("did:plc:other", repo), missing) {
		t.Fatal("declare disclosed another spindle to a stranger")
	}
	if got := declare(owner, repo); got.Code != http.StatusBadRequest || !strings.Contains(got.Body.String(), "OtherSpindle") {
		t.Fatalf("confirmed owner on another spindle: %d %s", got.Code, got.Body)
	}
	if refresher.calls != 0 {
		t.Fatalf("a refused declaration caused %d refreshes", refresher.calls)
	}
	knot.spindle = bannedTestAudience
	refresher.err = errors.New("knot went away after owner verification")
	if got := declare(owner, repo); got.Code != http.StatusServiceUnavailable {
		t.Errorf("owner outage: %d %s", got.Code, got.Body)
	}
	if got, err := d.RepoDeclarer(repo); err != nil || got != "" {
		t.Fatalf("failed declaration changed owner: %s %v", got, err)
	}
	refresher.err = nil
	if got := declare(owner, repo); got.Code != http.StatusOK {
		t.Fatalf("owner declared: %d %s", got.Code, got.Body)
	}
	if got, err := d.RepoDeclarer(repo); err != nil || got != owner {
		t.Fatalf("declarer: %s %v", got, err)
	}
}
