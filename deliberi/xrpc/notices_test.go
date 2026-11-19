package xrpc

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	tangled "tangled.org/core/api/org_tangled"
)

const (
	spaceA = "did:plc:spacea"
	spaceB = "did:plc:spaceb"
)

func postNotice(router http.Handler, sign func(string) string, nsid, body string) *httptest.ResponseRecorder {
	req := httptest.NewRequest(http.MethodPost, "/"+nsid, strings.NewReader(body))
	req.Header.Set("Authorization", "Bearer "+sign(nsid))
	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, req)
	return rec
}

func TestMirrorNoticesAreQueued(t *testing.T) {
	notices := make(chan SpaceNotice, 8)
	_, router, _, sign := newTestXrpcFull(t, func(x *Xrpc) {
		x.Config.MirrorDid = testActor
		x.SpaceNotices = notices
	})

	for _, test := range []struct {
		nsid   string
		body   string
		kind   SpaceNoticeKind
		spaces []syntax.DID
	}{
		{tangled.SpaceNotifyWriteNSID, `{"space":"` + spaceA + `","rev":"3jzfcijpj2z2a","ops":[],"blocks":{"$bytes":""}}`, SpaceChanged, []syntax.DID{spaceA}},
		{tangled.KnotNotifyLeaseGrantedNSID, `{"spaces":["` + spaceA + `","` + spaceB + `"]}`, SpaceChanged, []syntax.DID{spaceA, spaceB}},
		{tangled.KnotNotifyLeaseLapsedNSID, `{"spaces":["` + spaceB + `","not a did"]}`, SpaceLapsed, []syntax.DID{spaceB}},
		{tangled.SpaceNotifySpaceDeletedNSID, `{"space":"` + spaceA + `"}`, SpaceDeleted, []syntax.DID{spaceA}},
	} {
		t.Run(test.nsid, func(t *testing.T) {
			rec := postNotice(router, sign, test.nsid, test.body)
			if rec.Code != http.StatusOK {
				t.Fatalf("status = %d, body = %s", rec.Code, rec.Body.String())
			}
			select {
			case got := <-notices:
				if got.Kind != test.kind || len(got.Spaces) != len(test.spaces) {
					t.Fatalf("queued %+v, want kind %d for %v", got, test.kind, test.spaces)
				}
				for i, space := range test.spaces {
					if got.Spaces[i] != space {
						t.Fatalf("queued %+v, want %v", got.Spaces, test.spaces)
					}
				}
			default:
				t.Fatal("nothing queued")
			}
		})
	}
}

func TestNoticesFromAnyoneButTheMirrorAreRefused(t *testing.T) {
	notices := make(chan SpaceNotice, 8)
	_, router, _, sign := newTestXrpcFull(t, func(x *Xrpc) {
		x.Config.MirrorDid = "did:web:mirror.example"
		x.SpaceNotices = notices
	})

	rec := postNotice(router, sign, tangled.SpaceNotifyWriteNSID, `{"space":"`+spaceA+`"}`)
	if rec.Code != http.StatusForbidden {
		t.Fatalf("status = %d, want 403", rec.Code)
	}
	if len(notices) != 0 {
		t.Fatal("a notice from another did was queued")
	}
}

func TestNoticesAnswer502WhenTheQueueIsFull(t *testing.T) {
	notices := make(chan SpaceNotice, 1)
	_, router, _, sign := newTestXrpcFull(t, func(x *Xrpc) {
		x.Config.MirrorDid = testActor
		x.SpaceNotices = notices
	})

	body := `{"spaces":["` + spaceA + `"]}`
	if rec := postNotice(router, sign, tangled.KnotNotifyLeaseGrantedNSID, body); rec.Code != http.StatusOK {
		t.Fatalf("first status = %d", rec.Code)
	}
	if rec := postNotice(router, sign, tangled.KnotNotifyLeaseGrantedNSID, body); rec.Code != http.StatusBadGateway {
		t.Fatalf("status with a full queue = %d, want 502", rec.Code)
	}
}

func TestNoticesAreOffWithoutAMirror(t *testing.T) {
	for name, configure := range map[string]func(*Xrpc){
		"no mirror did": func(x *Xrpc) { x.SpaceNotices = make(chan SpaceNotice, 1) },
		"no queue":      func(x *Xrpc) { x.Config.MirrorDid = testActor },
	} {
		t.Run(name, func(t *testing.T) {
			_, router, _, sign := newTestXrpcFull(t, configure)
			rec := postNotice(router, sign, tangled.SpaceNotifyWriteNSID, `{"space":"`+spaceA+`"}`)
			if rec.Code != http.StatusNotFound {
				t.Fatalf("status = %d, want 404", rec.Code)
			}
		})
	}
}

func TestNoticeBodyHasToBeJSON(t *testing.T) {
	_, router, _, sign := newTestXrpcFull(t, func(x *Xrpc) {
		x.Config.MirrorDid = testActor
		x.SpaceNotices = make(chan SpaceNotice, 1)
	})
	rec := postNotice(router, sign, tangled.SpaceNotifyWriteNSID, `nope`)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want 400", rec.Code)
	}
}
