package spindle

import (
	"context"
	"net/http"
	"strings"
	"sync/atomic"
	"testing"
)

func TestManualTriggerWithARefDoesNotLetGitNearAnInternalKnot(t *testing.T) {
	h := newHookEnv(t)
	var gitRequests atomic.Int32
	h.knot.beforeAnswer = func(r *http.Request) {
		if strings.HasPrefix(r.URL.Path, "/did:") {
			gitRequests.Add(1)
		}
	}
	trigger := func() error {
		_, err := h.s.TriggerManual(context.Background(), testOwner, testRepoDid, testHexNew, "refs/heads/main", nil, nil)
		return err
	}

	// dev allows a loopback knot, which shows this fixture really gets git as far as the ref check
	h.s.cfg.Server.Dev = true
	if err := trigger(); gitRequests.Load() == 0 {
		t.Fatalf("a dev manual trigger with a ref never reached the knot's git (err %v), so the check below proves nothing", err)
	}

	h.s.cfg.Server.Dev = false
	gitRequests.Store(0)
	err := trigger()
	if got := gitRequests.Load(); got != 0 {
		t.Errorf("git sent %d requests to the loopback knot %s for a manual trigger with a ref (err %v), want none", got, h.knot.host(), err)
	}
}
