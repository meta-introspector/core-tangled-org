package deliberi

import (
	"context"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/repoident"
)

type deadlineMirror struct {
	*fakeSpaceMirror
	calls, bounded int
}

func (m *deadlineMirror) Ops(ctx context.Context, knot, space syntax.DID, since, cursor string) (*org_tangled.SpaceListRepoOps_Output, error) {
	m.calls++
	if _, ok := ctx.Deadline(); ok {
		m.bounded++
	}
	return m.fakeSpaceMirror.Ops(ctx, knot, space, since, cursor)
}

func TestAPullHasADeadline(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)
	mirror := &deadlineMirror{fakeSpaceMirror: w.mirror}
	w.privateSync.mirror = mirror
	w.dirty.Insert(repoDid)

	w.work(context.Background())

	if mirror.calls == 0 || mirror.bounded != mirror.calls {
		t.Errorf("%d of %d listRepoOps calls in a pull had a deadline, so a knot that answers slowly holds private sync forever", mirror.bounded, mirror.calls)
	}
}

// four times fillBudget, so the budget is what ends the sync, not the knot
const endlessCutoff = 512 << 20

func TestAKnotThatPagesForeverRunsOutOfBudget(t *testing.T) {
	w := newSpaceWorld(t)
	w.synced(t)

	var served atomic.Int64
	pad := strings.Repeat("a", 1<<20)
	mirror := httptest.NewServer(http.HandlerFunc(func(rw http.ResponseWriter, r *http.Request) {
		if served.Load() > endlessCutoff {
			http.Error(rw, `{"error":"Enough"}`, http.StatusInternalServerError)
			return
		}
		rw.Header().Set("Content-Type", "application/json")
		n, _ := fmt.Fprintf(rw, `{"ops":[],"cursor":"page-%d","pad":"%s"}`, served.Load(), pad)
		served.Add(int64(n))
	}))
	t.Cleanup(mirror.Close)
	knot := httptest.NewServer(http.HandlerFunc(func(rw http.ResponseWriter, r *http.Request) {
		fmt.Fprintf(rw, `{"did":"%s"}`, spaceKnot)
	}))
	t.Cleanup(knot.Close)
	signer, _ := newTestSigner(t)
	repos := identity.NewMockDirectory()
	repos.Insert(identity.Identity{
		DID:      repoDid,
		Services: map[string]identity.ServiceEndpoint{"tangled_knot": {Type: "TangledKnot", URL: knot.URL}},
	})
	w.privateSync.mirror = newMirrorClient(mirror.URL+"/", testMirrorDid, signer, repos, mirror.Client(), knot.Client(), repoident.AllowHTTP)
	w.dirty.Insert(repoDid)

	w.work(context.Background())

	if got := served.Load(); got > endlessCutoff {
		t.Errorf("one pull read %d MiB of listRepoOps pages before the mirror cut it off", got>>20)
	}
	if !w.failed.Contains(repoDid) {
		t.Error("a pull that ran out of budget isn't marked failed")
	}
}
