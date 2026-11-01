//go:build linux

package microvm

import (
	"maps"
	"testing"

	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/quota"
)

func TestQuotaCountsTheImageAndTheHostCountsTheBuffer(t *testing.T) {
	spec := ImageSpec{MemoryMiB: 8192, VCPUs: 6, Volumes: []Volume{{SizeMiB: 2048}}}
	got := (&Engine{}).QuotaResources(&models.Workflow{Data: &workflowState{ImageSpec: spec}})
	want := quota.Resources{
		quota.ResourceWorkflows: 1,
		quota.ResourceVCPUs:     6,
		quota.ResourceMemoryMiB: 8192,
		quota.ResourceDiskMiB:   2048,
	}
	if !maps.Equal(got, want) {
		t.Fatalf("QuotaResources() = %v, want %v", got, want)
	}
	if host := resourcesForImage(spec); host.MemoryMiB != 8192+runnerBufferMiB {
		t.Errorf("host budget memory = %d, want the image plus the runner's buffer", host.MemoryMiB)
	}
}
