package xrpc

import (
	"context"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/gorilla/websocket"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/config"
	"tangled.org/core/xrpc/serviceauth"
)

func newPrivateReadsServer(t *testing.T, private bool) (srv *httptest.Server, query string, sign func(iss syntax.DID, lxm string) string) {
	t.Helper()
	x, id, repo := newOrgPipelineXrpc(t)
	other := syntax.DID("did:plc:someoneelse")
	priv, dir := newKeyDirectory(t, syntax.DID(repo), other)
	x.Config = &config.Config{}
	x.Config.Server.LogDir = t.TempDir()
	x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), dir, bannedTestAudience)
	if err := x.Db.SetRepoPrivate(syntax.DID(repo), private); err != nil {
		t.Fatal(err)
	}
	srv = httptest.NewServer(x.Router())
	t.Cleanup(srv.Close)
	sign = func(iss syntax.DID, lxm string) string {
		t.Helper()
		nsid := syntax.NSID(lxm)
		token, err := auth.SignServiceAuth(iss, bannedTestAudience, time.Minute, &nsid, priv)
		if err != nil {
			t.Fatal(err)
		}
		return token
	}
	return srv, "?repo=" + repo + "&pipeline=" + id.String(), sign
}

func TestAPrivateRepoShowsItsPipelinesOnlyToTheKnotsReadTokens(t *testing.T) {
	get := org_tangled.CiGetPipelineNSID
	repo := syntax.DID("did:plc:orgpipelinerepo")
	for _, tc := range []struct {
		name    string
		private bool
		header  func(sign func(syntax.DID, string) string) string
		query   func(sign func(syntax.DID, string) string) string
		want    int
	}{
		{"a public repo needs no token", false, nil, nil, http.StatusOK},
		{"no token", true, nil, nil, http.StatusNotFound},
		{"the repo's token for this method", true, func(s func(syntax.DID, string) string) string { return s(repo, get) }, nil, http.StatusOK},
		{"the repo's token in the url doesn't count", true, nil, func(s func(syntax.DID, string) string) string { return s(repo, get) }, http.StatusNotFound},
		{"the repo's token for another method", true, func(s func(syntax.DID, string) string) string { return s(repo, org_tangled.CiQueryPipelinesNSID) }, nil, http.StatusNotFound},
		{"someone else's own token", true, func(s func(syntax.DID, string) string) string { return s("did:plc:someoneelse", get) }, nil, http.StatusNotFound},
		{"garbage", true, func(func(syntax.DID, string) string) string { return "nope" }, nil, http.StatusNotFound},
	} {
		t.Run(tc.name, func(t *testing.T) {
			srv, q, sign := newPrivateReadsServer(t, tc.private)
			if tc.query != nil {
				q += "&token=" + tc.query(sign)
			}
			req, _ := http.NewRequest(http.MethodGet, srv.URL+"/"+get+q, nil)
			if tc.header != nil {
				req.Header.Set("Authorization", "Bearer "+tc.header(sign))
			}
			resp, err := http.DefaultClient.Do(req)
			if err != nil {
				t.Fatal(err)
			}
			resp.Body.Close()
			if resp.StatusCode != tc.want {
				t.Fatalf("getPipeline = %d, want %d", resp.StatusCode, tc.want)
			}
		})
	}
}

func TestAPrivateRepoUpgradesTheLogStreamOnlyWithAReadToken(t *testing.T) {
	srv, q, sign := newPrivateReadsServer(t, true)
	url := "ws" + strings.TrimPrefix(srv.URL, "http") + "/" + org_tangled.CiSubscribePipelineLogsNSID + q

	if conn, resp, err := websocket.DefaultDialer.Dial(url, nil); err == nil {
		conn.Close()
		t.Fatal("upgraded without a token")
	} else if resp == nil || resp.StatusCode != http.StatusNotFound {
		t.Fatalf("no token: %v, %v", resp, err)
	}

	token := sign("did:plc:orgpipelinerepo", org_tangled.CiSubscribePipelineLogsNSID)
	if conn, _, err := websocket.DefaultDialer.Dial(url+"&token="+token, nil); err == nil {
		conn.Close()
		t.Fatal("upgraded with the token in the url")
	}

	dialer := websocket.Dialer{Subprotocols: []string{TokenProtocol, token}}
	conn, _, err := dialer.Dial(url, nil)
	if err != nil {
		t.Fatalf("with a read token: %v", err)
	}
	defer conn.Close()
	if got := conn.Subprotocol(); got != TokenProtocol {
		t.Fatalf("protocol = %q, want only the marker back", got)
	}
}

func TestARefusedPrivateReadLooksLikeARepoSpindleNeverHeardOf(t *testing.T) {
	srv, q, sign := newPrivateReadsServer(t, true)
	repo := syntax.DID("did:plc:orgpipelinerepo")
	ghost := "did:plc:zzzzzzzzzzzzzzzzzzzzzzzz"
	answer := func(nsid, query, token string) string {
		t.Helper()
		req, _ := http.NewRequest(http.MethodGet, srv.URL+"/"+nsid+query, nil)
		if token != "" {
			req.Header.Set("Authorization", "Bearer "+token)
		}
		resp, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		body, _ := io.ReadAll(resp.Body)
		return fmt.Sprintf("%d %s", resp.StatusCode, body)
	}
	for _, nsid := range []string{
		org_tangled.CiGetPipelineNSID,
		org_tangled.CiQueryPipelinesNSID,
		org_tangled.CiGetWorkflowDefinitionNSID,
		org_tangled.CiListWorkflowDefinitionsNSID,
		org_tangled.CiSubscribePipelineLogsNSID,
	} {
		query := q + "&workflow=ci.yml"
		want := answer(nsid, strings.Replace(query, repo.String(), ghost, 1), "")
		for name, token := range map[string]string{
			"no token":               "",
			"someone else's token":   sign("did:plc:someoneelse", nsid),
			"an issuer nobody knows": sign("did:web:nonexistent.invalid", nsid),
		} {
			if got := answer(nsid, query, token); got != want {
				t.Errorf("%s with %s = %s, want what an unknown repo gets: %s", nsid, name, got, want)
			}
		}
	}
}

type downDirectory struct {
	*identity.MockDirectory
	down syntax.DID
}

func (d *downDirectory) LookupDID(ctx context.Context, did syntax.DID) (*identity.Identity, error) {
	if did == d.down {
		return nil, identity.ErrDIDResolutionFailed
	}
	return d.MockDirectory.LookupDID(ctx, did)
}

func TestAPrivateReadWithAnUnreachableRepoDidLooksLikeAMissingRepo(t *testing.T) {
	x, id, repo := newOrgPipelineXrpc(t)
	priv, dir := newKeyDirectory(t)
	x.Config = &config.Config{}
	x.Config.Server.LogDir = t.TempDir()
	x.ServiceAuth = serviceauth.NewServiceAuth(slog.Default(), &downDirectory{MockDirectory: dir, down: syntax.DID(repo)}, bannedTestAudience)
	if err := x.Db.SetRepoPrivate(syntax.DID(repo), true); err != nil {
		t.Fatal(err)
	}
	srv := httptest.NewServer(x.Router())
	t.Cleanup(srv.Close)
	get := org_tangled.CiGetPipelineNSID
	nsid := syntax.NSID(get)
	token, err := auth.SignServiceAuth(syntax.DID(repo), bannedTestAudience, time.Minute, &nsid, priv)
	if err != nil {
		t.Fatal(err)
	}
	answer := func(repo, token string) string {
		t.Helper()
		req, _ := http.NewRequest(http.MethodGet, srv.URL+"/"+get+"?repo="+repo+"&pipeline="+id.String(), nil)
		if token != "" {
			req.Header.Set("Authorization", "Bearer "+token)
		}
		resp, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		body, _ := io.ReadAll(resp.Body)
		return fmt.Sprintf("%d %s", resp.StatusCode, body)
	}
	want := answer("did:plc:zzzzzzzzzzzzzzzzzzzzzzzz", "")
	if got := answer(repo, token); got != want {
		t.Fatalf("a token from an unreachable repo did = %s, want what an unknown repo gets: %s", got, want)
	}
}

func TestALogStreamFindsItsTokenPastAnotherAuthorizationScheme(t *testing.T) {
	srv, q, sign := newPrivateReadsServer(t, true)
	url := "ws" + strings.TrimPrefix(srv.URL, "http") + "/" + org_tangled.CiSubscribePipelineLogsNSID + q
	token := sign("did:plc:orgpipelinerepo", org_tangled.CiSubscribePipelineLogsNSID)
	dialer := websocket.Dialer{Subprotocols: []string{TokenProtocol, token}}
	conn, resp, err := dialer.Dial(url, http.Header{"Authorization": {"Basic dXNlcjpwYXNz"}})
	if err != nil {
		t.Fatalf("with a read token and basic auth: %v, %v", resp, err)
	}
	conn.Close()
}
