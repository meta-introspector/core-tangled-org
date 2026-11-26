package xrpc

import (
	"os"
	"strconv"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
)

func TestSpindleRepoPrincipalRoutesAreBoundToTheirSpindle(t *testing.T) {
	mintMethods := spindleMintPushMethods(t)
	f := newRepoPrincipalFixture(t)
	f.x.Declarer = &fakeDeclarer{err: knotclient.ErrNotFound}
	// ban the owner, not the issuer, so only the repo-principal check stops the request
	if err := f.d.PutBan(db.BanEntry{SubjectDid: f.ownerDid}); err != nil {
		t.Fatal(err)
	}
	router, sign := routerAs(t, f, f.repoDid)
	classes := privacyClasses()
	for _, route := range walkRoutes(t, router) {
		t.Run(route.nsid, func(t *testing.T) {
			class, ok := classes[route.nsid]
			if !ok {
				t.Fatal("add a privacy class and request fixture for this route")
			}
			answer := f.answerAs(t, router, sign, route, class, f.repoDid)
			repoPrincipalPath := strings.HasPrefix(answer, "403 ") && strings.Contains(answer, "This repo is banned on this spindle.")
			if repoPrincipalPath != (class.kind == repoPrincipal) {
				t.Errorf("repo-principal probe disagrees with privacy class: %s", answer)
			}
			if repoPrincipalPath != mintMethods[route.nsid] {
				t.Errorf("repo-principal route = %t, in Rust SPINDLE_REPO_PUSH_METHODS = %t", repoPrincipalPath, mintMethods[route.nsid])
			}
		})
		delete(mintMethods, route.nsid)
	}
	for nsid := range mintMethods {
		t.Errorf("Rust SPINDLE_REPO_PUSH_METHODS lists %s, but spindle has no such route", nsid)
	}
}

func spindleMintPushMethods(t *testing.T) map[string]bool {
	t.Helper()
	const path = "../../knot2/crates/knot-xrpc/src/mint.rs"
	source, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	_, tail, found := strings.Cut(string(source), "const SPINDLE_REPO_PUSH_METHODS: &[&str] = &[")
	entries, _, closed := strings.Cut(tail, "];")
	if !found || !closed {
		t.Fatalf("could not read SPINDLE_REPO_PUSH_METHODS in %s", path)
	}
	methods := map[string]bool{}
	for entry := range strings.SplitSeq(entries, ",") {
		entry = strings.TrimSpace(entry)
		if entry == "" {
			continue
		}
		method, err := strconv.Unquote(entry)
		if err != nil {
			t.Fatalf("invalid Rust method literal %q: %v", entry, err)
		}
		if _, err := syntax.ParseNSID(method); err != nil || methods[method] {
			t.Fatalf("invalid or duplicate Rust method %q", method)
		}
		methods[method] = true
	}
	return methods
}
