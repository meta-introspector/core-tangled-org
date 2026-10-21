package serviceauth

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"net/http"
	"testing"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
)

type failingDir struct {
	identity.Directory
	err error
}

func (d failingDir) LookupDID(context.Context, syntax.DID) (*identity.Identity, error) {
	return nil, d.err
}

func TestVerifyServiceAuth_FailedLookupIsRetryable(t *testing.T) {
	_, priv := newTestServiceAuth(t)
	dir := failingDir{Directory: identity.NewMockDirectory(), err: errors.New("plc is down")}
	sa := NewServiceAuth(slog.New(slog.NewTextHandler(io.Discard, nil)), dir, testAudience)
	lxm := syntax.NSID(testLxm)

	rec, seen := serve(sa, "/xrpc/"+testLxm, signed(t, priv, &lxm))
	// a 4xx makes the knot drop the event, so this has to be a 503
	if rec.Code != http.StatusServiceUnavailable {
		t.Fatalf("status = %d, want 503 when the issuer can't be resolved; body=%s", rec.Code, rec.Body.String())
	}
	if seen != nil {
		t.Fatalf("handler ran for %s", *seen)
	}
}

func TestVerifyServiceAuth_WrongKeyIsStillForbidden(t *testing.T) {
	sa, _ := newTestServiceAuth(t)
	other, err := atcrypto.GeneratePrivateKeyP256()
	if err != nil {
		t.Fatal(err)
	}
	lxm := syntax.NSID(testLxm)

	rec, _ := serve(sa, "/xrpc/"+testLxm, signed(t, other, &lxm))
	if rec.Code != http.StatusForbidden {
		t.Fatalf("status = %d, want 403 for a token the issuer's key didn't sign", rec.Code)
	}
}
