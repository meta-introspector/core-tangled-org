package main

import (
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net/http/httptest"
	"slices"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/jetstream"
	"tangled.org/core/repoident"
)

var (
	sha1Oid   = strings.Repeat("a", 40)
	sha256Oid = strings.Repeat("b", 64)
)

func decodeBody(t *testing.T, body string) (indexRequest, error) {
	t.Helper()
	return decodeIndexRequest(httptest.NewRequest("POST", "/admin/enqueueIndex", strings.NewReader(body)))
}

func TestDecodeIndexRequest_Accepts(t *testing.T) {
	cases := map[string]struct {
		name, oid, wantRef string
	}{
		"a branch and a sha1": {name: "main", oid: sha1Oid, wantRef: "refs/heads/main"},
		"HEAD and a sha256":   {name: "HEAD", oid: sha256Oid, wantRef: "HEAD"},
	}
	for label, tc := range cases {
		t.Run(label, func(t *testing.T) {
			req, err := decodeBody(t, fmt.Sprintf(`{"repo":"did:plc:limpet","branches":[{"Name":%q,"Version":%q}]}`, tc.name, tc.oid))
			if err != nil {
				t.Fatalf("decodeIndexRequest: %v", err)
			}
			if req.Repo.String() != "did:plc:limpet" {
				t.Errorf("Repo = %q, want did:plc:limpet", req.Repo)
			}
			want := indexBranch{Name: branchName(tc.name), Version: objectID(tc.oid)}
			if len(req.Branches) != 1 || req.Branches[0] != want {
				t.Errorf("Branches = %v, want %v", req.Branches, want)
			}
			if got := req.Branches[0].Name.Ref(); got != tc.wantRef {
				t.Errorf("Ref = %q, want %q", got, tc.wantRef)
			}
		})
	}
}

func TestDecodeIndexRequest_RejectsBadRequests(t *testing.T) {
	cases := map[string]string{
		"branch name is a git option": fmt.Sprintf(`{"repo":"did:plc:limpet","branches":[{"Name":"-d","Version":%q}]}`, sha1Oid),
		"version is a git option":     `{"repo":"did:plc:limpet","branches":[{"Name":"main","Version":"--upload-pack=touch /tmp/pwned"}]}`,
		"version is a ref":            `{"repo":"did:plc:limpet","branches":[{"Name":"main","Version":"refs/heads/main"}]}`,
		"version is short hex":        `{"repo":"did:plc:limpet","branches":[{"Name":"main","Version":"deadbeef"}]}`,
		"branch name walks up":        fmt.Sprintf(`{"repo":"did:plc:limpet","branches":[{"Name":"../../objects","Version":%q}]}`, sha1Oid),
		"branch name is a full ref":   fmt.Sprintf(`{"repo":"did:plc:limpet","branches":[{"Name":"refs/heads/main","Version":%q}]}`, sha1Oid),
		"branch name is empty":        fmt.Sprintf(`{"repo":"did:plc:limpet","branches":[{"Name":"","Version":%q}]}`, sha1Oid),
		"repo isn't a did":            fmt.Sprintf(`{"repo":"limpet","branches":[{"Name":"main","Version":%q}]}`, sha1Oid),
		"repo is absent":              fmt.Sprintf(`{"branches":[{"Name":"main","Version":%q}]}`, sha1Oid),
		"branches are absent":         `{"repo":"did:plc:limpet"}`,
		"branches are empty":          `{"repo":"did:plc:limpet","branches":[]}`,
		"unknown field":               fmt.Sprintf(`{"repo":"did:plc:limpet","branches":[{"Name":"main","Version":%q}],"shards":3}`, sha1Oid),
	}
	for name, body := range cases {
		t.Run(name, func(t *testing.T) {
			if _, err := decodeBody(t, body); err == nil {
				t.Errorf("decodeIndexRequest accepted %s", body)
			}
		})
	}
}

func TestRepoCloneURL(t *testing.T) {
	knot, err := repoident.ParseKnotURL("https://knot.oyster.cafe", repoident.RequireHTTPS)
	if err != nil {
		t.Fatalf("ParseKnotURL: %v", err)
	}
	repo := Repo{Did: "did:plc:limpet", Owner: "did:plc:akshay", Slug: syntax.RecordKey("3kkkkkkkkkkkk"), Knot: knot}
	const want = "https://knot.oyster.cafe/did:plc:limpet"
	if got := repo.CloneURL(); got != want {
		t.Errorf("CloneURL = %q, want %q", got, want)
	}
}

func refsEvent(t *testing.T, op, rkey, defaultBranch string, refLines ...string) *jetstream.Event {
	t.Helper()
	return refsEventEncoded(t, base64.StdEncoding, op, rkey, defaultBranch, refLines...)
}

// hydrant pads $bytes, while atproto's own encoding leaves the padding off
func refsEventEncoded(t *testing.T, enc *base64.Encoding, op, rkey, defaultBranch string, refLines ...string) *jetstream.Event {
	t.Helper()
	record, err := json.Marshal(map[string]any{
		"$type":         org_tangled.GitRefsNSID,
		"defaultBranch": defaultBranch,
		"refs":          map[string]string{"$bytes": enc.EncodeToString([]byte(strings.Join(refLines, "\n") + "\n"))},
	})
	if err != nil {
		t.Fatal(err)
	}
	return &jetstream.Event{Did: "did:plc:limpet", Kind: jetstream.EventKindCommit, Commit: &jetstream.Commit{
		Operation:  op,
		Collection: org_tangled.GitRefsNSID,
		RKey:       rkey,
		Record:     record,
	}}
}

func TestRefsIndexRequest(t *testing.T) {
	refs := []string{
		sha1Oid + " refs/heads/main",
		sha256Oid + " refs/heads/trunk",
		strings.Repeat("c", 40) + " refs/tags/trunk",
	}
	trunk := []indexBranch{{Name: "trunk", Version: objectID(sha256Oid)}}
	cases := map[string]struct {
		evt  *jetstream.Event
		want []indexBranch
	}{
		"update indexes the default branch":  {evt: refsEvent(t, jetstream.CommitOperationUpdate, "self", "trunk", refs...), want: trunk},
		"create indexes the default branch":  {evt: refsEvent(t, jetstream.CommitOperationCreate, "self", "trunk", refs...), want: trunk},
		"unpadded bytes are read too":        {evt: refsEventEncoded(t, base64.RawStdEncoding, jetstream.CommitOperationUpdate, "self", "trunk", refs...), want: trunk},
		"delete is skipped":                  {evt: refsEvent(t, jetstream.CommitOperationDelete, "self", "trunk", refs...)},
		"other rkey is skipped":              {evt: refsEvent(t, jetstream.CommitOperationUpdate, "other", "trunk", refs...)},
		"unpushed default branch is skipped": {evt: refsEvent(t, jetstream.CommitOperationUpdate, "self", "dev", refs...)},
		"tag named like the default branch":  {evt: refsEvent(t, jetstream.CommitOperationUpdate, "self", "trunk", refs[2])},
		"bad sha on the default branch":      {evt: refsEvent(t, jetstream.CommitOperationUpdate, "self", "main", "--upload-pack=x refs/heads/main")},
		"default branch is a git option":     {evt: refsEvent(t, jetstream.CommitOperationUpdate, "self", "-d", sha1Oid+" refs/heads/-d")},
	}
	for label, tc := range cases {
		t.Run(label, func(t *testing.T) {
			req, ok := refsIndexRequest(tc.evt)
			if ok != (tc.want != nil) {
				t.Fatalf("ok = %v, want %v (req %v)", ok, tc.want != nil, req)
			}
			if !ok {
				return
			}
			if req.Repo != "did:plc:limpet" || !slices.Equal(req.Branches, tc.want) {
				t.Errorf("req = %+v, want did:plc:limpet with %v", req, tc.want)
			}
		})
	}
}

func TestQueueNeverRunsARepoTwice(t *testing.T) {
	repo := func(s string) repoident.RepoDid {
		did, err := repoident.NewRepoDid(s)
		if err != nil {
			t.Fatal(err)
		}
		return did
	}
	limpet, barnacle := repo("did:plc:limpet"), repo("did:plc:barnacle")
	at := func(did repoident.RepoDid, oid string) indexRequest {
		return indexRequest{Repo: did, Branches: []indexBranch{{Name: "main", Version: objectID(oid)}}}
	}
	pop := func(q *Queue) indexRequest {
		t.Helper()
		item, ok := q.Pop()
		if !ok {
			t.Fatal("Pop found nothing to run")
		}
		return item.req
	}

	q := NewQueue(10)
	q.Enqueue(at(limpet, sha1Oid), nil)
	if got := pop(q); got.Repo != limpet {
		t.Fatalf("first pop = %s, want limpet", got.Repo)
	}

	// pushed while its first job runs, then pushed again
	q.Enqueue(at(limpet, strings.Repeat("c", 40)), nil)
	q.Enqueue(at(limpet, strings.Repeat("d", 40)), nil)
	q.Enqueue(at(barnacle, sha1Oid), nil)
	if got := pop(q); got.Repo != barnacle {
		t.Fatalf("pop while limpet runs = %s, want barnacle", got.Repo)
	}
	if item, ok := q.Pop(); ok {
		t.Fatalf("limpet handed out twice: %+v", item.req)
	}
	if q.Start(limpet) {
		t.Fatal("forceIndex got limpet while its job runs")
	}

	q.Finish(limpet)
	if got := pop(q); got.Repo != limpet || got.Branches[0].Version != objectID(strings.Repeat("d", 40)) {
		t.Fatalf("after finish = %+v, want limpet at its newest push", got)
	}
}
