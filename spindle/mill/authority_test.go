package mill

import (
	"context"
	"errors"
	"sync/atomic"
	"testing"
	"time"

	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/secrets"

	millproto "tangled.org/core/spindle/mill/proto"
)

var errNoAuthority = errors.New("repo not found")

func TestABidWithoutAuthorityAsksNoExecutor(t *testing.T) {
	m := New(discardLogger(), Config{TopK: 1, BidTimeout: time.Second})
	asked := make(chan string, 1)
	addReplyingCandidateSession(t, m, "node-1", nil, 0, asked, reserveReply{accepted: true})
	wf := testWorkflow("build")
	wf.RepoPrivate = true
	wf.CheckAuthority = func(context.Context) error { return errNoAuthority }
	wid := models.WorkflowId{PipelineId: models.PipelineId("pipeline"), Name: "build"}
	if lease, err := m.bid(context.Background(), "dummy", wid, wf); lease != nil {
		t.Fatalf("bid = %v, %v; want no lease", lease, err)
	}
	if got := drainAsked(asked); len(got) != 0 {
		t.Fatalf("executors %v were asked for a seat", got)
	}
}

func TestACommitWithoutAuthoritySendsNoSecrets(t *testing.T) {
	m := New(discardLogger(), Config{BidTimeout: time.Second})
	wf := testWorkflow("build")
	wf.RepoPrivate = true
	wf.CheckAuthority = func(context.Context) error { return errNoAuthority }
	lease := newLease("lease-1", "node-1", "inc-1", "dummy")
	lease.wid = models.WorkflowId{PipelineId: models.PipelineId("r"), Name: "build"}
	wf.Data.(*millWorkflowState).Lease = lease
	m.mu.Lock()
	m.leases[lease.id] = lease
	m.mu.Unlock()

	var commits atomic.Int32
	sess := newSession("node-1", "inc-1", nil, scriptedEncoder(func(msg *millproto.Message) error {
		if msg.GetCommitLease() != nil {
			commits.Add(1)
		}
		return nil
	}), discardLogger())
	m.attachSession(sess)
	m.sessionReady(sess)

	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	if err := m.commitAndWait(ctx, wf, []secrets.UnlockedSecret{{Key: "TOKEN", Value: "hunter2"}}); err == nil {
		t.Fatal("a commit without authority succeeded")
	}
	if n := commits.Load(); n != 0 {
		t.Fatalf("%d commits carried the secrets to the executor", n)
	}
}
