package spindle

import (
	"errors"
	"testing"

	"tangled.org/core/spindle/xrpc"
)

func TestProvenKnotNoticeRetriesTransientAuthorityFailure(t *testing.T) {
	e := newEnsureEnv(t)
	e.privateManifest(e.spindleDid())
	e.grant(testBob)
	e.declarePrivateFixture(t)
	e.knot.failing = true
	push := pushEvent("refs/heads/main", "skip-ci")
	if _, err := e.s.NotifyEvent(t.Context(), e.k, testRepoDid, push); !errors.Is(err, xrpc.ErrNotifyBusy) {
		t.Fatalf("notice during authority outage: %v, want a retry", err)
	}
	e.knot.failing = false
	if _, err := e.s.NotifyEvent(t.Context(), e.k, testRepoDid, push); err != nil {
		t.Fatalf("notice after recovery: %v", err)
	}
}
