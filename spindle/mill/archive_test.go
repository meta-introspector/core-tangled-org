package mill

import (
	"context"
	"errors"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/observability"
)

func TestArchiveAuthorizationUsesTheLiveLease(t *testing.T) {
	e := newGitTokenEnv(t, true)
	lease := e.m.leases["lease-1"]
	lease.setState(leaseRunning)
	var checked int
	var refusal error
	lease.checkAuthority = func(context.Context) error {
		checked++
		return refusal
	}
	if err := e.m.authorizeArchive(e.sess, "lease-1", false); err != nil || checked != 1 {
		t.Fatalf("current lease: checks = %d, err = %v", checked, err)
	}
	refusal = errors.New("repo authorization revoked")
	if err := e.m.authorizeArchive(e.sess, "lease-1", false); !errors.Is(err, refusal) {
		t.Fatalf("revoked repo: err = %v", err)
	}
	lease.nodeID = "another-node"
	if err := e.m.authorizeArchive(e.sess, "lease-1", false); err == nil || checked != 2 {
		t.Fatalf("unrelated lease: checks = %d, err = %v", checked, err)
	}
}

func TestLegacyArchiveRecoveryRequiresProvenPublicLease(t *testing.T) {
	e := newGitTokenEnv(t, false)
	lease := e.m.leases["lease-1"]
	lease.setState(leaseRunning)
	allowed := true
	e.m.SetRunResumePolicy(func(context.Context, syntax.DID, models.PipelineId) bool { return allowed })
	lease.visibility = observability.VisibilityPrivate
	if err := e.m.authorizeArchive(e.sess, lease.id, true); err == nil {
		t.Fatal("legacy private archive was authorized")
	}
	lease.visibility = observability.VisibilityUnknown
	allowed = false
	if err := e.m.authorizeArchive(e.sess, lease.id, true); err == nil {
		t.Fatal("unproved legacy archive was authorized")
	}
	allowed = true
	if err := e.m.authorizeArchive(e.sess, lease.id, true); err != nil {
		t.Fatalf("legacy archive with current public run proof: %v", err)
	}
}
