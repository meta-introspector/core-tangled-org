package deliberi

import (
	"context"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/xrpc/serviceauth"
)

type pocketCall struct {
	query url.Values
	iss   syntax.DID
}

func fakePocket(t *testing.T, status int, body string) (*pocketClient, *[]pocketCall) {
	t.Helper()
	signer, verifier := newTestSigner(t)
	auth := serviceauth.NewServiceAuth(slog.New(slog.NewTextHandler(io.Discard, nil)), verifier, "did:web:tangled.org")
	var calls []pocketCall
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		const nsid = "com.bad-example.pocket.getRecord"
		if r.URL.Path != "/xrpc/"+nsid {
			t.Errorf("path = %s", r.URL.Path)
		}
		iss, err := auth.Verify(r.Context(), strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer "), nsid)
		if err != nil {
			t.Errorf("token rejected: %v", err)
		}
		calls = append(calls, pocketCall{query: r.URL.Query(), iss: iss})
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(status)
		fmt.Fprint(w, body)
	}))
	t.Cleanup(srv.Close)
	return newPocketClient(srv.URL+"/", "did:web:tangled.org", signer, srv.Client()), &calls
}

func TestPocketDeclarationIsReadAsDeliberiForTheOwner(t *testing.T) {
	client, calls := fakePocket(t, http.StatusOK,
		`{"uri":"at://did:plc:owner/org.tangled.repo.declaration/cove","value":{"$type":"org.tangled.repo.declaration","repo":"did:plc:space","createdAt":"2026-11-01T00:00:00Z"}}`)

	repo, err := client.Declaration(context.Background(), "did:plc:owner", "cove")
	if err != nil || repo != testSpace {
		t.Fatalf("Declaration = %q, %v", repo, err)
	}
	want := url.Values{"repo": {"did:plc:owner"}, "collection": {"org.tangled.repo.declaration"}, "rkey": {"cove"}}
	if len(*calls) != 1 || (*calls)[0].query.Encode() != want.Encode() || (*calls)[0].iss != "did:web:deliberi.example" {
		t.Fatalf("pocket saw %+v, want %v from deliberi", *calls, want)
	}
}

func TestPocketMissIsNamedAndEveryOtherFailureIsNot(t *testing.T) {
	for name, test := range map[string]struct {
		status   int
		body     string
		notFound bool
	}{
		"missing":      {http.StatusBadRequest, `{"error":"RecordNotFound"}`, true},
		"not a reader": {http.StatusBadRequest, `{"error":"Forbidden"}`, false},
		"down":         {http.StatusInternalServerError, `oops`, false},
		"no repo":      {http.StatusOK, `{"value":{"createdAt":"2026-11-01T00:00:00Z"}}`, false},
	} {
		t.Run(name, func(t *testing.T) {
			client, _ := fakePocket(t, test.status, test.body)
			_, err := client.Declaration(context.Background(), "did:plc:owner", "cove")
			if err == nil || errors.Is(err, errRecordNotFound) != test.notFound {
				t.Fatalf("err = %v, want not found = %v", err, test.notFound)
			}
		})
	}
}

func TestPocketIsNotAskedForANameThatCantBeADeclaration(t *testing.T) {
	client, calls := fakePocket(t, http.StatusOK, `{}`)
	for _, slug := range []string{"", "not a slug", "a/b", ".."} {
		_, err := client.Declaration(context.Background(), "did:plc:owner", slug)
		if !errors.Is(err, errRecordNotFound) {
			t.Errorf("slug %q: err = %v, want the declaration counted as missing", slug, err)
		}
	}
	if len(*calls) != 0 {
		t.Fatalf("pocket was asked %d times", len(*calls))
	}
}

func TestPocketAnswersPastTheCapAreRefused(t *testing.T) {
	client, _ := fakePocket(t, http.StatusOK, `{"value":{"repo":"did:plc:space","createdAt":"`+strings.Repeat("a", pocketLimit)+`"}}`)
	if _, err := client.Declaration(context.Background(), "did:plc:owner", "cove"); !errors.Is(err, errTooLarge) {
		t.Fatalf("err = %v, want a refusal for being too large", err)
	}
}
