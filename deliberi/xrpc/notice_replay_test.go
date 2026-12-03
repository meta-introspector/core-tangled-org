package xrpc

import (
	"net/http"
	"testing"

	tangled "tangled.org/core/api/org_tangled"
)

func TestMirrorNoticeTokenIsSingleUse(t *testing.T) {
	notices := make(chan SpaceNotice, 4)
	_, router, _, sign := newTestXrpcFull(t, func(x *Xrpc) {
		x.Config.MirrorDid = testActor
		x.SpaceNotices = notices
	})
	const method = tangled.SpaceNotifyWriteNSID
	const body = `{"space":"` + spaceA + `"}`
	fixed := sign(method)
	statuses := []struct {
		name  string
		token string
		want  int
	}{
		{"first notice", fixed, http.StatusOK},
		{"already used", fixed, http.StatusForbidden},
		{"fresh notice", sign(method), http.StatusOK},
	}
	for _, step := range statuses {
		res := postJSON(t, router, method, body, func(string) string { return step.token })
		if res.Code != step.want {
			t.Fatalf("%s: status = %d, want %d", step.name, res.Code, step.want)
		}
	}
	if len(notices) != 2 {
		t.Fatalf("queued %d notices, want two", len(notices))
	}
}
