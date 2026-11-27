package xrpc

import (
	"context"
	"errors"
	"net/http"
	"testing"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/knotclient"
)

type brokenNoticeDirectory struct{ identity.Directory }

func (d brokenNoticeDirectory) LookupDID(context.Context, syntax.DID) (*identity.Identity, error) {
	return nil, errors.New("directory unavailable")
}

func TestKnotNoticeDirectoryOutageIsRetryable(t *testing.T) {
	f := newNotifyFixture(t)
	f.x.Knots = knotclient.New(brokenNoticeDirectory{f.dir}, http.DefaultClient, false)
	if w := f.post(t, f.goodToken(t), pushBody(notifyRepo)); w.Code != http.StatusServiceUnavailable || len(f.ev.calls) != 0 {
		t.Fatalf("directory outage: %d %s (%d dispatches), want a retry without dispatch", w.Code, w.Body.String(), len(f.ev.calls))
	}
}
