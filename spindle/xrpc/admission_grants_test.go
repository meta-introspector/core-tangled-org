package xrpc

import (
	"github.com/bluesky-social/indigo/atproto/syntax"
	"net/http"
	"strings"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/xrpc/serviceauth"
	"testing"
)

func TestRepoAdmissionIsForOwnersNotCollaborators(t *testing.T) {
	for _, state := range []string{"public", "private"} {
		t.Run(state, func(t *testing.T) {
			f := newRepoPrincipalFixture(t)
			if err := f.d.AddToAllowlist(f.ownerDid); err != nil {
				t.Fatal(err)
			}
			if state == "private" {
				if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
					t.Fatal(err)
				}
			}
			f.x.Config.Server.Admission = config.AdmissionClosed
			key, dir := newKeyDirectory(t, f.repoDid, f.pusherDid)
			f.x.ServiceAuth = serviceauth.NewServiceAuth(f.x.Logger, dir, bannedTestAudience)
			read := walkedRoute{http.MethodGet, org_tangled.CiQueryPipelinesNSID}
			write := walkedRoute{http.MethodPost, org_tangled.EventNotifyEventNSID}
			sign := func(issuer, controller syntax.DID) func(string) string {
				return func(method string) string {
					token, err := signTestPrincipal(key, issuer, controller, bannedTestAudience, syntax.NSID(method))
					if err != nil {
						t.Fatal(err)
					}
					return token
				}
			}
			router := f.x.Router()
			reads := sign(f.pusherDid, "")
			if state == "private" {
				reads = sign(f.repoDid, f.pusherDid)
			}
			if got := f.answerAs(t, router, reads, read, privacyClasses()[read.nsid], f.repoDid); !strings.HasPrefix(got, "200 ") {
				t.Errorf("read: %s", got)
			}
			if got := f.answerAs(t, router, sign(f.pusherDid, ""), write, privacyClasses()[write.nsid], f.repoDid); !strings.HasPrefix(got, "200 ") {
				t.Errorf("push: %s", got)
			}
		})
	}
}
