package models

import (
	"testing"

	"tangled.org/core/workflow"
)

func TestTrustedPipelineSourceRequiresConsistentCheckoutMetadata(t *testing.T) {
	target := "did:web:target.example"
	fork := "did:web:fork.example"
	for _, tc := range []struct {
		name    string
		repo    *string
		source  *string
		trusted bool
	}{
		{name: "target checkout", repo: &target, trusted: true},
		{name: "consistent target source", repo: &target, source: &target, trusted: true},
		{name: "fork checkout", repo: &fork, source: &fork},
		{name: "contradictory source", repo: &fork, source: &target},
		{name: "missing checkout", source: &target},
	} {
		t.Run(tc.name, func(t *testing.T) {
			metadata := &workflow.TriggerMetadata{SourceRepo: tc.source}
			if tc.repo != nil {
				metadata.Repo = &workflow.TriggerRepo{RepoDid: tc.repo}
			}
			if got := TrustedPipelineSource(metadata, target); got != tc.trusted {
				t.Fatalf("TrustedPipelineSource() = %t, want %t", got, tc.trusted)
			}
		})
	}
}

// the mill executor decides caches from the spec alone. a pull's trust has to be in it
func TestTrustedPipelineSourceOnlyTrustsAPullFromABranchOfTheRepo(t *testing.T) {
	target := "did:web:target.example"
	for _, tc := range []struct {
		name    string
		pull    *workflow.PullRequestTriggerData
		trusted bool
	}{
		{name: "branch of the repo", pull: &workflow.PullRequestTriggerData{SourceBranch: "feature"}, trusted: true},
		{name: "fork or approved pull", pull: &workflow.PullRequestTriggerData{}},
		{name: "no pull data"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			metadata := &workflow.TriggerMetadata{
				Kind:        string(workflow.TriggerKindPullRequest),
				Repo:        &workflow.TriggerRepo{RepoDid: &target},
				PullRequest: tc.pull,
			}
			if got := TrustedPipelineSource(metadata, target); got != tc.trusted {
				t.Fatalf("TrustedPipelineSource() = %t, want %t", got, tc.trusted)
			}
		})
	}
}
