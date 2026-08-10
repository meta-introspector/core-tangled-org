package types

import (
	"testing"

	"tangled.org/core/api/tangled"
)

func TestPipelinesByCommitKeepsNewestFirstPipeline(t *testing.T) {
	newest := &tangled.CiPipeline{Id: "newest", Commit: "shared"}
	older := &tangled.CiPipeline{Id: "older", Commit: "shared"}
	other := &tangled.CiPipeline{Id: "other", Commit: "other"}

	got := PipelinesByCommit([]*tangled.CiPipeline{
		newest,
		nil,
		other,
		older,
	})

	if len(got) != 2 {
		t.Fatalf("got %d mapped commits, want 2: %#v", len(got), got)
	}
	if got["shared"].Id() != "newest" {
		t.Fatalf("shared commit mapped to pipeline %q, want newest", got["shared"].Id())
	}
	if got["other"].Id() != "other" {
		t.Fatalf("other commit mapped to pipeline %q, want other", got["other"].Id())
	}
}

func TestScheduleTrigger(t *testing.T) {
	trigger := Trigger{CiPipeline_Trigger: &tangled.CiPipeline_Trigger{
		CiTrigger_Schedule: &tangled.CiTrigger_Schedule{
			Ref:         "refs/heads/main",
			Sha:         "5c378116b9d0348ef6bd790240dee66f61acaccf",
			ScheduledAt: "2026-08-10T12:39:00Z",
		},
	}}

	if !trigger.IsSchedule() {
		t.Fatal("schedule trigger was not recognized")
	}
	if got := trigger.TargetRef(); got != "main" {
		t.Fatalf("TargetRef() = %q, want main", got)
	}
}
