package quota_test

import (
	"context"
	"errors"
	"path/filepath"
	"testing"
	"time"

	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/spindle/quota"
)

type depthObserver struct{ queued chan struct{} }

func (o depthObserver) RecordDecision(string, string, bool, bool, string) {}
func (o depthObserver) RecordWait(string, string, time.Duration)          {}
func (o depthObserver) SetWaitDepth(_ string, depth int64) {
	if depth > 0 {
		select {
		case o.queued <- struct{}{}:
		default:
		}
	}
}

func workflowLimitManager(t *testing.T, defaults quota.Resources, observer quota.Observer) *quota.Manager {
	t.Helper()
	d, err := db.Make(context.Background(), filepath.Join(t.TempDir(), "spindle.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { d.Close() })
	mgr := quota.NewManager(db.NewQuotaStore(d, quota.Defaults{quota.ScopeRepo: defaults}), 5*time.Millisecond, observer)
	t.Cleanup(mgr.Close)
	return mgr
}

func workflowRequest(key string, vcpus int64) quota.ReserveRequest {
	return quota.ReserveRequest{
		ID:       key,
		Kind:     quota.KindWorkflow,
		Key:      key,
		Identity: quota.Identity{OwnerDID: "did:web:alice", RepoDID: "did:web:alice/repo"},
		Resources: quota.Resources{
			quota.ResourceWorkflows: 1,
			quota.ResourceVCPUs:     vcpus,
		},
	}
}

func wantWorkflowLimitError(t *testing.T, err error) {
	t.Helper()
	var denial *quota.LimitDenial
	if !errors.As(err, &denial) || !errors.Is(err, quota.ErrDenied) {
		t.Fatalf("Acquire() error = %v, want a refusal", err)
	}
	if denial.Scope != quota.ScopeRepo || denial.Resource != quota.ResourceWorkflowVCPUs || denial.Requested != 6 || denial.Limit != 2 {
		t.Fatalf("refusal = %+v, want 6 against the repo's 2 per-workflow vCPUs", denial)
	}
}

func TestAcquireRefusesWorkflowOverItsLimit(t *testing.T) {
	mgr := workflowLimitManager(t, quota.Resources{quota.ResourceWorkflowVCPUs: 2}, nil)
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	_, err := mgr.Acquire(ctx, workflowRequest("big", 6))
	wantWorkflowLimitError(t, err)
}

func TestAcquireRefusesWorkflowOverItsLimitBehindAQueue(t *testing.T) {
	observer := depthObserver{queued: make(chan struct{}, 1)}
	mgr := workflowLimitManager(t, quota.Resources{quota.ResourceWorkflows: 1, quota.ResourceWorkflowVCPUs: 2}, observer)

	first, err := mgr.Acquire(context.Background(), workflowRequest("first", 2))
	if err != nil {
		t.Fatal(err)
	}

	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	queued := make(chan error, 1)
	go func() {
		lease, err := mgr.Acquire(ctx, workflowRequest("second", 2))
		if err == nil {
			lease.Release()
		}
		queued <- err
	}()
	select {
	case <-observer.queued:
	case <-ctx.Done():
		t.Fatal("second workflow never queued")
	}
	big := make(chan error, 1)
	go func() {
		_, err := mgr.Acquire(ctx, workflowRequest("big", 6))
		big <- err
	}()

	wantWorkflowLimitError(t, <-big)
	first.Release()
	if err := <-queued; err != nil {
		t.Fatalf("queued workflow within its limit failed: %v", err)
	}
}

func TestAcquireRecordsTheRefusingLimit(t *testing.T) {
	metrics := observability.NewMetrics()
	mgr := workflowLimitManager(t, quota.Resources{quota.ResourceWorkflowVCPUs: 2}, metrics.QuotaObserver())
	if _, err := mgr.Acquire(context.Background(), workflowRequest("big", 6)); !errors.Is(err, quota.ErrDenied) {
		t.Fatalf("Acquire() error = %v, want a permanent denial", err)
	}

	families, err := metrics.Registry().Gather()
	if err != nil {
		t.Fatal(err)
	}
	var recorded []string
	for _, family := range families {
		if family.GetName() != "spindle_quota_decisions_total" {
			continue
		}
		for _, metric := range family.GetMetric() {
			labels := map[string]string{}
			for _, label := range metric.GetLabel() {
				labels[label.GetName()] = label.GetValue()
			}
			if labels["decision"] == "rejected" {
				recorded = append(recorded, labels["resource"]+"/"+labels["reason"])
			}
		}
	}
	if len(recorded) != 1 || recorded[0] != quota.ResourceWorkflowVCPUs+"/"+quota.ReasonRepoLimit {
		t.Fatalf("rejections recorded = %v, want [%s/%s]", recorded, quota.ResourceWorkflowVCPUs, quota.ReasonRepoLimit)
	}
}
