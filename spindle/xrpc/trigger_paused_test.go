package xrpc

import (
	"net/http"
	"strings"
	"testing"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
)

func TestTriggerOfAPausedOwnerIs403OwnerPaused(t *testing.T) {
	for _, private := range []bool{false, true} {
		t.Run(map[bool]string{false: "public", true: "private"}[private], func(t *testing.T) {
			f := newRepoPrincipalFixture(t)
			f.x.Config.Server.Admission = config.AdmissionClosed
			if private {
				if err := f.d.SetRepoPrivate(f.repoDid, true); err != nil {
					t.Fatal(err)
				}
			}
			if w := f.orgListSecrets(f.pusherDid, f.repoDid); w.Code != http.StatusOK {
				t.Errorf("paused settings = %d %s", w.Code, w.Body)
			}
			w := f.call(f.x.handleOrgTangledEventNotifyEvent, http.MethodPost, "/"+org_tangled.EventNotifyEventNSID, f.repoDid, triggerInput(f.repoDid))
			if w.Code != http.StatusForbidden || !strings.Contains(w.Body.String(), "OwnerPaused") {
				t.Fatalf("status = %d, want 403 OwnerPaused: %s", w.Code, w.Body)
			}
			if f.x.Trigger.(*mockTrigger).triggered {
				t.Fatal("paused trigger reached dispatch")
			}
		})
	}
}
