package spindle

import (
	"context"
	"errors"
	"net/http"
	"path/filepath"
	"strings"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/repoident"
	"tangled.org/core/repoverify"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/xrpc"
)

// anyone can call describe, so spindle must not resolve and clone a source it doesn't serve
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
	resolved := 0
	s := &Spindle{
		db:    d,
		knots: knotclient.New(nil, http.DefaultClient, true),
		verify: func(context.Context, repoident.RepoDid) (repoverify.Result, error) {
			resolved++
			return repoverify.Result{}, errors.New("nothing to resolve here")
		},
	}

	_, err = s.DescribeWorkflowDefinition(ctx, repo, strings.Repeat("a", 40), "did:plc:strangersource")
	if resolved != 0 {
		t.Fatalf("the unserved source repo was resolved over the network %d times, want 0", resolved)
	}
	if !errors.Is(err, xrpc.ErrSourceRepoNotServed) {
		t.Fatalf("describe with an unserved source repo = %v, want ErrSourceRepoNotServed", err)
	}
}
