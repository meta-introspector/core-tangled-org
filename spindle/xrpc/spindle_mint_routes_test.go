package xrpc

import (
	"os"
	"strconv"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/internal/repoaccess"
)

func TestSpindleMintMethodsMatchRegisteredRoutes(t *testing.T) {
	const readList, pushList = "SPINDLE_REPO_READS", "SPINDLE_REPO_PUSH_METHODS"
	reads, writes := spindleMintMethods(t, readList), spindleMintMethods(t, pushList)
	routes := walkRoutes(t, newRepoPrincipalFixture(t).x.Router())
	classes := privacyClasses()
	for _, route := range routes {
		class, ok := classes[route.nsid]
		if !ok {
			t.Errorf("%s %s has no privacy class", route.method, route.nsid)
			continue
		}
		method := repoaccess.ClassifyMethod(syntax.NSID(route.nsid))
		readGrant := method == repoaccess.ReadMethod
		writeGrant := method == repoaccess.PushMethod || method == repoaccess.SettingsMethod
		if readGrant != (class.kind == privateRead) || writeGrant != (class.kind == repoPrincipal) {
			t.Errorf("%s: route privacy class disagrees with grant class %d", route.nsid, method)
		}
		if reads[route.nsid] != readGrant {
			t.Errorf("%s: read class differs from %s", route.nsid, readList)
		}
		if writes[route.nsid] != writeGrant {
			t.Errorf("%s: write class differs from %s", route.nsid, pushList)
		}
		delete(reads, route.nsid)
		delete(writes, route.nsid)
	}
	for nsid := range reads {
		t.Errorf("%s lists unregistered route %s", readList, nsid)
	}
	for nsid := range writes {
		t.Errorf("%s lists unregistered route %s", pushList, nsid)
	}
}

func spindleMintMethods(t *testing.T, list string) map[string]bool {
	t.Helper()
	const path = "../../knot2/crates/knot-xrpc/src/mint.rs"
	source, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	_, tail, found := strings.Cut(string(source), "const "+list+": &[&str] = &[")
	entries, _, closed := strings.Cut(tail, "];")
	if !found || !closed {
		t.Fatalf("could not read %s in %s", list, path)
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
