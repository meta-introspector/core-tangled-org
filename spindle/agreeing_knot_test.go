package spindle

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"

	"github.com/bluesky-social/indigo/atproto/identity"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
)

// visibility is unset, which means public. the manifest lists this spindle and the owner,
// and every other record answers with an empty value
func agreeingKnot(s *Spindle, repo db.Repo) *knotclient.Client {
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{DID: repo.RepoDid, Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: "https://" + repo.Knot}}})
	client := &http.Client{Transport: accessTransport(func(r *http.Request) (*http.Response, error) {
		w := httptest.NewRecorder()
		var value any = map[string]string{}
		if r.URL.Query().Get("collection") == org_tangled.RepoManifestNSID {
			spindle := s.cfg.Server.Did().String()
			value = org_tangled.RepoManifest{Spindle: &spindle, Declaration: &org_tangled.RepoManifest_Declaration{Owner: repo.Owner.String(), Name: repo.Rkey.String()}}
		}
		json.NewEncoder(w).Encode(map[string]any{"cid": "bafy", "value": value})
		return w.Result(), nil
	})}
	return knotclient.New(dir, client, true)
}
