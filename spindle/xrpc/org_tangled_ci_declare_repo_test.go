package xrpc

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/knotclient"
)

type fakeDeclarer struct {
	caller, repo syntax.DID
	err          error
}

func (f *fakeDeclarer) DeclareRepo(_ context.Context, caller, repoDid syntax.DID) error {
	f.caller, f.repo = caller, repoDid
	return f.err
}

func TestDeclareRepo(t *testing.T) {
	const caller, repo = syntax.DID("did:plc:owner"), syntax.DID("did:plc:secret")
	for _, c := range []struct {
		err    error
		status int
		tag    string
	}{
		{nil, http.StatusOK, ""},
		{fmt.Errorf("reading: %w", knotclient.ErrNotFound), http.StatusNotFound, "RepoNotFound"},
		{fmt.Errorf("resolving: %w", identity.ErrDIDNotFound), http.StatusNotFound, "RepoNotFound"},
		{ErrOtherSpindle, http.StatusBadRequest, "OtherSpindle"},
	} {
		declarer := &fakeDeclarer{err: c.err}
		x := &Xrpc{Logger: slog.Default(), Declarer: declarer}
		body, _ := json.Marshal(org_tangled.CiDeclareRepo_Input{Repo: repo.String()})
		req := withActor(httptest.NewRequest(http.MethodPost, "/"+org_tangled.CiDeclareRepoNSID, bytes.NewReader(body)), caller)
		w := httptest.NewRecorder()
		x.handleOrgTangledCiDeclareRepo(w, req)
		if w.Code != c.status || !strings.Contains(w.Body.String(), c.tag) {
			t.Errorf("%v: %d %s, want %d %s", c.err, w.Code, w.Body.String(), c.status, c.tag)
		}
		if declarer.caller != caller || declarer.repo != repo {
			t.Errorf("declared %s for %s, want the caller and the input repo", declarer.repo, declarer.caller)
		}
	}
}
