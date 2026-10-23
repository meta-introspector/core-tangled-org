package repoverify

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/samber/lo"
	orgtangled "tangled.org/core/api/org_tangled"
	"tangled.org/core/api/tangled"
	"tangled.org/core/idresolver"
	"tangled.org/core/repoident"
	"tangled.org/core/xrpc/xrpcclient"
)

const (
	testRepoDid  = repoident.RepoDid("did:plc:limpet")
	testOwnerDid = "did:plc:akshay"
)

func writeJSON(w http.ResponseWriter, status int, body any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(body)
}

func manifestServer(t *testing.T, servedRepoDid repoident.RepoDid, value any) *httptest.Server {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		query := r.URL.Query()
		if r.URL.Path != "/xrpc/"+getRecordNSID ||
			query.Get("repo") != testRepoDid.String() ||
			query.Get("collection") != orgtangled.RepoManifestNSID ||
			query.Get("rkey") != "self" {
			http.NotFound(w, r)
			return
		}
		writeJSON(w, http.StatusOK, map[string]any{
			"uri":   fmt.Sprintf("at://%s/%s/self", servedRepoDid, orgtangled.RepoManifestNSID),
			"cid":   "bafyreigh2akiscaildc6en5ynqogjsamobsgxbbtjirkcqlhhjpacqyb5u",
			"value": value,
		})
	}))
	t.Cleanup(srv.Close)
	return srv
}

func manifest(owner, name string) map[string]any {
	return map[string]any{
		"$type":       orgtangled.RepoManifestNSID,
		"declaration": map[string]any{"owner": owner, "name": name},
		"createdAt":   "2026-10-01T00:00:00Z",
	}
}

// old go knots have no getRecord at all
func describeRepoServer(t *testing.T, describedRepoDid repoident.RepoDid) *httptest.Server {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/xrpc/"+tangled.RepoDescribeRepoNSID {
			http.NotFound(w, r)
			return
		}
		writeJSON(w, http.StatusOK, tangled.RepoDescribeRepo_Output{
			RepoDid:  describedRepoDid.String(),
			OwnerDid: testOwnerDid,
			Rkey:     "3kkkkkkkkkkkk",
		})
	}))
	t.Cleanup(srv.Close)
	return srv
}

func verifyKnot(t *testing.T, knotURL string, dev bool) (Result, error) {
	t.Helper()
	resolver := idresolver.NewMockResolver(idresolver.MockDirectory{Ident: &identity.Identity{
		Services: map[string]identity.ServiceEndpoint{
			repoident.KnotServiceID: {Type: repoident.KnotServiceType, URL: knotURL},
		},
	}})
	return New(resolver, dev)(context.Background(), testRepoDid)
}

func mustOwn(t *testing.T, result Result) Ownership {
	t.Helper()
	ownership, ok := result.Ownership()
	if !ok {
		t.Fatalf("Answer = %s, want %s", result.Answer(), AnswerOwner)
	}
	if ownership.OwnerDid.String() != testOwnerDid {
		t.Errorf("OwnerDid = %q, want %q", ownership.OwnerDid, testOwnerDid)
	}
	return ownership
}

func TestNew_ReadsTheOwnerFromTheManifest(t *testing.T) {
	srv := manifestServer(t, testRepoDid, manifest(testOwnerDid, "Limpet-Shell"))

	result, err := verifyKnot(t, srv.URL+"/repo/m5326fp3qemiriiqypxv6rrhai", true)
	if err != nil {
		t.Fatalf("dev mode should accept an http knot endpoint: %v", err)
	}
	ownership := mustOwn(t, result)
	if ownership.Slug != "limpet-shell" {
		t.Errorf("Slug = %q, want the lowercased name", ownership.Slug)
	}
	if ownership.Name != "Limpet-Shell" {
		t.Errorf("Name = %q, want the declared name", ownership.Name)
	}
	if result.KnotURL.String() != srv.URL {
		t.Errorf("KnotURL = %q, want %q", result.KnotURL, srv.URL)
	}
}

func TestNew_FallsBackToDescribeRepoOnAKnotWithoutGetRecord(t *testing.T) {
	srv := describeRepoServer(t, testRepoDid)

	result, err := verifyKnot(t, srv.URL, true)
	if err != nil {
		t.Fatalf("an old knot still answers through describeRepo: %v", err)
	}
	ownership := mustOwn(t, result)
	if ownership.Slug != "3kkkkkkkkkkkk" || ownership.Name != "3kkkkkkkkkkkk" {
		t.Errorf("Slug, Name = %q, %q, want the sh.tangled.repo rkey for both", ownership.Slug, ownership.Name)
	}
}

func TestNew_Answers(t *testing.T) {
	cases := map[string]struct {
		status int
		body   string
		want   Answer
	}{
		"a knot that doesn't host the repoDid refutes it":          {http.StatusBadRequest, `{"error":"RepoNotFound","message":"couldn't find repo"}`, AnswerAbsent},
		"a hosted repo without a manifest names no owner":          {http.StatusBadRequest, `{"error":"RecordNotFound","message":"couldn't locate record"}`, AnswerUnset},
		"a knot with neither route will answer with an empty body": {http.StatusNotFound, "", AnswerNoRoute},
		"a 404 body without an error name can't claim the route":   {http.StatusNotFound, `{"message":"not found"}`, AnswerNoRoute},
		"a proxy json-ifying its own 404 never answers":            {http.StatusNotFound, `{"error":"NotFound","message":"no upstream"}`, AnswerNoRoute},
		"an unimplemented method is no route":                      {http.StatusNotImplemented, `{"error":"MethodNotImplemented"}`, AnswerNoRoute},
	}
	for name, tc := range cases {
		t.Run(name, func(t *testing.T) {
			srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
				if tc.body != "" {
					w.Header().Set("Content-Type", "application/json")
				}
				w.WriteHeader(tc.status)
				_, _ = w.Write([]byte(tc.body))
			}))
			t.Cleanup(srv.Close)

			result, err := verifyKnot(t, srv.URL, true)
			if err != nil {
				t.Fatalf("this is an answer, not a failure: %v", err)
			}
			if result.Answer() != tc.want {
				t.Errorf("Answer = %s, want %s", result.Answer(), tc.want)
			}
			if _, ok := result.Ownership(); ok {
				t.Error("a refusal won't identify an owner")
			}
		})
	}
}

func TestNew_ADescribeRepoRefusalOnAnOldKnot(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/xrpc/"+tangled.RepoDescribeRepoNSID {
			http.NotFound(w, r)
			return
		}
		writeJSON(w, http.StatusNotFound, map[string]string{"error": "RepoNotFound"})
	}))
	t.Cleanup(srv.Close)

	result, err := verifyKnot(t, srv.URL, true)
	if err != nil {
		t.Fatalf("verify: %v", err)
	}
	if result.Answer() != AnswerAbsent {
		t.Errorf("Answer = %s, want %s", result.Answer(), AnswerAbsent)
	}
}

func TestNew_Rejections(t *testing.T) {
	target := manifestServer(t, testRepoDid, manifest(testOwnerDid, "limpet"))
	otherRepo := manifestServer(t, "did:plc:anemone", manifest(testOwnerDid, "limpet"))
	oldOtherRepo := describeRepoServer(t, "did:plc:anemone")
	noDeclaration := manifestServer(t, testRepoDid, map[string]any{"createdAt": "2026-10-01T00:00:00Z"})
	badOwner := manifestServer(t, testRepoDid, manifest("akshay", "limpet"))
	badName := manifestServer(t, testRepoDid, manifest(testOwnerDid, "lim/pet"))
	warming := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		writeJSON(w, http.StatusServiceUnavailable, map[string]string{"error": "Warming"})
	}))
	t.Cleanup(warming.Close)
	redirector := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, target.URL+r.URL.RequestURI(), http.StatusFound)
	}))
	t.Cleanup(redirector.Close)

	cases := map[string]struct {
		knotURL  string
		dev      bool
		want     string
		sentinel error
	}{
		"http endpoint outside dev mode":             {target.URL, false, "must use https", nil},
		"knot redirects elsewhere":                   {redirector.URL, true, "manifest on", nil},
		"identity declares no knot":                  {"", true, "", repoident.ErrNoKnotService},
		"manifest for another repo":                  {otherRepo.URL, true, "did:plc:anemone", ErrKnotAnswer},
		"describeRepo answers for another repo":      {oldOtherRepo.URL, true, `repoDid "did:plc:anemone"`, ErrKnotAnswer},
		"manifest without a declaration":             {noDeclaration.URL, true, "without a declaration", ErrKnotAnswer},
		"manifest owner that isn't a did":            {badOwner.URL, true, "", ErrKnotAnswer},
		"manifest name that can't be a slug":         {badName.URL, true, `name "lim/pet"`, ErrKnotAnswer},
		"a warming knot is a failure, not an answer": {warming.URL, true, "manifest on", xrpcclient.ErrXrpcFailed},
	}
	for name, tc := range cases {
		t.Run(name, func(t *testing.T) {
			_, err := verifyKnot(t, tc.knotURL, tc.dev)
			if err == nil {
				t.Fatalf("verify accepted a knot it should reject")
			}
			if !strings.Contains(err.Error(), tc.want) {
				t.Errorf("error = %v, want one mentioning %q", err, tc.want)
			}
			if tc.sentinel != nil && !errors.Is(err, tc.sentinel) {
				t.Errorf("error = %v, want one matching %v", err, tc.sentinel)
			}
		})
	}
}

func TestRetriable(t *testing.T) {
	retriable := []error{
		errors.New("connection refused"),
		fmt.Errorf("manifest: %w", xrpcclient.ErrXrpcFailed),
	}
	terminal := append([]error{nil}, lo.Map(terminalErrors, func(e error, _ int) error {
		return fmt.Errorf("manifest: %w", e)
	})...)
	for _, err := range retriable {
		if !Retriable(err) {
			t.Errorf("Retriable(%v) = false, want true, since the knot may answer the next call", err)
		}
	}
	for _, err := range terminal {
		if Retriable(err) {
			t.Errorf("Retriable(%v) = true, want false, since the answer won't change on a retry", err)
		}
	}
}
