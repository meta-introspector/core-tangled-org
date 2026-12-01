package xrpc

import (
	"net/http"
	"strings"
	"tangled.org/core/api/org_tangled"
	"testing"
)

func TestPrivateReadRequiresDelegatedToken(t *testing.T) {
	f := newRepoPrincipalFixture(t)
	if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
		t.Fatal(err)
	}
	direct, sign := routerAs(t, f, f.ownerDid)
	route := walkedRoute{http.MethodGet, org_tangled.CiQueryPipelinesNSID}
	class := privacyClasses()[route.nsid]
	missing := f.answerAs(t, direct, sign, route, class, "did:plc:missing")
	if got := f.answerAs(t, direct, sign, route, class, f.repoDid); got != missing || !strings.HasPrefix(missing, "404 ") {
		t.Fatalf("direct private read: %s; missing: %s", got, missing)
	}
}
