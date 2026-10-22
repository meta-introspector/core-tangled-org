package spindle

import (
	"context"
	"errors"
	"net/http"
	"path/filepath"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/xrpc"
)

// anyone can call describe, and an unserved source must never get cloned
func TestDescribeRefusesASourceRepoThisSpindleDoesNotServe(t *testing.T) {
	ctx := context.Background()
	d, err := db.Make(ctx, filepath.Join(t.TempDir(), "spindle.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { d.Close() })
	repo := syntax.DID("did:plc:describetarget")
	if err := d.AddRepo(db.Repo{Knot: "knot.test", Owner: "did:plc:owner", Rkey: "repo", RepoDid: repo}); err != nil {
		t.Fatal(err)
	}
	source := syntax.DID("did:plc:strangersource")
	knot := newFakeKnot(t)
	dir := identity.NewMockDirectory()
	dir.Insert(identity.Identity{
		DID:      source,
		Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: knot.srv.URL}},
	})
	s := &Spindle{db: d, knots: knotclient.New(dir, http.DefaultClient, true)}

	_, err = s.DescribeWorkflowDefinition(ctx, repo, strings.Repeat("a", 40), source)
	if got := knot.count(); got != 0 {
		t.Fatalf("the unserved source repo cost its knot %d requests, want 0", got)
	}
	if !errors.Is(err, xrpc.ErrSourceRepoNotServed) {
		t.Fatalf("describe with an unserved source repo = %v, want ErrSourceRepoNotServed", err)
	}
}
