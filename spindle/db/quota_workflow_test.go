package db

import (
	"context"
	"testing"

	"tangled.org/core/spindle/quota"
)

var bob1 = quota.Identity{OwnerDID: "did:web:bob", RepoDID: "did:web:bob/repo1"}

func reserveWorkflow(t *testing.T, qs *QuotaStore, id quota.Identity, key string, resources quota.Resources) quota.Reservation {
	t.Helper()
	res, err := qs.Reserve(context.Background(), quota.ReserveRequest{
		Kind:      quota.KindWorkflow,
		Key:       key,
		Identity:  id,
		Resources: resources,
	})
	if err != nil {
		t.Fatal(err)
	}
	return res
}

func bigWorkflow(vcpus int64) quota.Resources {
	return quota.Resources{
		quota.ResourceWorkflows: 1,
		quota.ResourceVCPUs:     vcpus,
		quota.ResourceMemoryMiB: 2048,
		quota.ResourceDiskMiB:   1024,
	}
}

func wantWorkflowDenial(t *testing.T, res quota.Reservation, reason, resource string) {
	t.Helper()
	if res.Allowed || res.Temporary || res.Reason != reason || res.Resource != resource {
		t.Fatalf("reservation = %+v, want a permanent %s denial on %s", res, reason, resource)
	}
}

func TestWorkflowLimitRepoOverride(t *testing.T) {
	ctx := context.Background()
	qs := NewQuotaStore(newTestDB(t), quota.Defaults{
		quota.ScopeRepo: {quota.ResourceWorkflowVCPUs: 2},
	})
	if err := qs.SetLimit(ctx, alice1.RepoDID, quota.ResourceWorkflowVCPUs, 6); err != nil {
		t.Fatal(err)
	}

	if res := reserveWorkflow(t, qs, alice1, "big", bigWorkflow(6)); !res.Allowed {
		t.Fatalf("overridden repo was refused a workflow within its limit: %+v", res)
	}
	wantWorkflowDenial(t, reserveWorkflow(t, qs, alice2, "big", bigWorkflow(6)), quota.ReasonRepoLimit, quota.ResourceWorkflowVCPUs)
	if res := reserveWorkflow(t, qs, alice2, "small", bigWorkflow(2)); !res.Allowed {
		t.Fatalf("a workflow at the default limit was refused: %+v", res)
	}
}

func TestWorkflowLimitUserOverride(t *testing.T) {
	ctx := context.Background()
	qs := NewQuotaStore(newTestDB(t), quota.Defaults{
		quota.ScopeUser: {quota.ResourceWorkflowVCPUs: 2},
	})
	if err := qs.SetLimit(ctx, alice1.OwnerDID, quota.ResourceWorkflowVCPUs, 6); err != nil {
		t.Fatal(err)
	}

	for _, id := range []quota.Identity{alice1, alice2} {
		if res := reserveWorkflow(t, qs, id, "big", bigWorkflow(6)); !res.Allowed {
			t.Fatalf("%s was refused a workflow within its owner's limit: %+v", id.RepoDID, res)
		}
	}
	wantWorkflowDenial(t, reserveWorkflow(t, qs, bob1, "big", bigWorkflow(6)), quota.ReasonUserLimit, quota.ResourceWorkflowVCPUs)
}

func TestWorkflowLimitNeedsBothScopes(t *testing.T) {
	ctx := context.Background()
	qs := NewQuotaStore(newTestDB(t), quota.Defaults{
		quota.ScopeRepo: {quota.ResourceWorkflowVCPUs: 2},
		quota.ScopeUser: {quota.ResourceWorkflowVCPUs: 2},
	})
	if err := qs.SetLimit(ctx, alice1.RepoDID, quota.ResourceWorkflowVCPUs, 6); err != nil {
		t.Fatal(err)
	}
	wantWorkflowDenial(t, reserveWorkflow(t, qs, alice1, "big", bigWorkflow(6)), quota.ReasonUserLimit, quota.ResourceWorkflowVCPUs)

	if err := qs.SetLimit(ctx, alice1.OwnerDID, quota.ResourceWorkflowVCPUs, 6); err != nil {
		t.Fatal(err)
	}
	if res := reserveWorkflow(t, qs, alice1, "big", bigWorkflow(6)); !res.Allowed {
		t.Fatalf("workflow within both overrides was refused: %+v", res)
	}
}

func TestWorkflowLimitMemoryAndDisk(t *testing.T) {
	qs := NewQuotaStore(newTestDB(t), quota.Defaults{
		quota.ScopeRepo: {quota.ResourceWorkflowMemoryMiB: 2048, quota.ResourceWorkflowDiskMiB: 1024},
	})
	if res := reserveWorkflow(t, qs, alice1, "fits", bigWorkflow(2)); !res.Allowed {
		t.Fatalf("workflow at the memory and disk limits was refused: %+v", res)
	}

	memory := bigWorkflow(2)
	memory[quota.ResourceMemoryMiB] = 2049
	wantWorkflowDenial(t, reserveWorkflow(t, qs, alice1, "memory", memory), quota.ReasonRepoLimit, quota.ResourceWorkflowMemoryMiB)

	disk := bigWorkflow(2)
	disk[quota.ResourceDiskMiB] = 1025
	wantWorkflowDenial(t, reserveWorkflow(t, qs, alice1, "disk", disk), quota.ReasonRepoLimit, quota.ResourceWorkflowDiskMiB)
}

func TestWorkflowLimitLeavesConcurrencyAlone(t *testing.T) {
	ctx := context.Background()
	qs := NewQuotaStore(newTestDB(t), quota.Defaults{
		quota.ScopeRepo: {quota.ResourceVCPUs: 8, quota.ResourceWorkflowVCPUs: 4},
	})

	for _, key := range []string{"a", "b"} {
		if res := reserveWorkflow(t, qs, alice1, key, bigWorkflow(4)); !res.Allowed {
			t.Fatalf("workflow %s within both limits was refused: %+v", key, res)
		}
	}
	res := reserveWorkflow(t, qs, alice1, "c", bigWorkflow(1))
	if res.Allowed || !res.Temporary || res.Resource != quota.ResourceVCPUs {
		t.Fatalf("third workflow = %+v, want it queued on the concurrent vcpus limit", res)
	}

	usages, err := qs.ListUsage(ctx)
	if err != nil {
		t.Fatal(err)
	}
	for _, u := range usages {
		if u.Scope == quota.ScopeRepo && u.Resource == quota.ResourceVCPUs && u.Used != 8 {
			t.Errorf("repo vcpus used = %d, want 8", u.Used)
		}
		if _, ok := quota.WorkflowLimits[u.Resource]; ok {
			t.Errorf("per-workflow limit %s shows up as usage: %+v", u.Resource, u)
		}
	}
}

func TestWorkflowLimitRefusesInsteadOfQueueing(t *testing.T) {
	qs := NewQuotaStore(newTestDB(t), quota.Defaults{
		quota.ScopeRepo: {quota.ResourceVCPUs: 16, quota.ResourceWorkflowVCPUs: 4},
	})
	for _, key := range []string{"a", "b", "c"} {
		if res := reserveWorkflow(t, qs, alice1, key, bigWorkflow(4)); !res.Allowed {
			t.Fatalf("workflow %s was refused: %+v", key, res)
		}
	}
	wantWorkflowDenial(t, reserveWorkflow(t, qs, alice1, "big", bigWorkflow(6)), quota.ReasonRepoLimit, quota.ResourceWorkflowVCPUs)

	res, denied, err := qs.CheckDenied(context.Background(), quota.ReserveRequest{
		Kind:      quota.KindWorkflow,
		Key:       "big",
		Identity:  alice1,
		Resources: bigWorkflow(6),
	})
	if err != nil {
		t.Fatal(err)
	}
	if !denied {
		t.Fatalf("queued waiters would not see the per-workflow denial: %+v", res)
	}
}

func TestWorkflowLimitStaysOutOfTheSubjectGauge(t *testing.T) {
	qs := NewQuotaStore(newTestDB(t), quota.Defaults{
		quota.ScopeRepo: {quota.ResourceVCPUs: 8, quota.ResourceWorkflowVCPUs: 4},
	})
	if res := reserveWorkflow(t, qs, alice1, "a", bigWorkflow(4)); !res.Allowed {
		t.Fatalf("workflow was refused: %+v", res)
	}
	snapshot, err := qs.MetricsSnapshot(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	for scope, resources := range snapshot.Subjects {
		for limit := range quota.WorkflowLimits {
			if counts, ok := resources[limit]; ok {
				t.Errorf("%s subjects carry per-workflow limit %s: %v", scope, limit, counts)
			}
		}
	}
	if snapshot.Subjects[quota.ScopeRepo][quota.ResourceVCPUs]["under_limit"] != 1 {
		t.Errorf("repo vcpus subjects = %v, want one under the limit", snapshot.Subjects[quota.ScopeRepo][quota.ResourceVCPUs])
	}
}
