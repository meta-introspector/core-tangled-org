package models

import (
	"testing"

	"tangled.org/core/api/tangled"
	"tangled.org/core/workflow"
)

func TestPipelineEnvVars_PushBranch(t *testing.T) {
	tr := &tangled.Pipeline_TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: &tangled.Pipeline_PushTriggerData{
			NewSha: "abc123def456",
			OldSha: "000000000000",
			Ref:    "refs/heads/main",
		},
		Repo: &tangled.Pipeline_TriggerRepo{
			Knot:          "example.com",
			Did:           "did:plc:user123",
			Repo:          sp("my-repo"),
			RepoDid:       sp("did:plc:boltless"),
			DefaultBranch: "main",
		},
	}
	id := PipelineId("123123")
	env := PipelineEnvVars(tr, id)

	// Check standard CI variable
	if env["CI"] != "true" {
		t.Errorf("Expected CI='true', got '%s'", env["CI"])
	}

	// Check ref variables
	if env["TANGLED_REF"] != "refs/heads/main" {
		t.Errorf("Expected TANGLED_REF='refs/heads/main', got '%s'", env["TANGLED_REF"])
	}
	if env["TANGLED_REF_NAME"] != "main" {
		t.Errorf("Expected TANGLED_REF_NAME='main', got '%s'", env["TANGLED_REF_NAME"])
	}
	if env["TANGLED_REF_TYPE"] != "branch" {
		t.Errorf("Expected TANGLED_REF_TYPE='branch', got '%s'", env["TANGLED_REF_TYPE"])
	}

	// Check SHA variables
	if env["TANGLED_SHA"] != "abc123def456" {
		t.Errorf("Expected TANGLED_SHA='abc123def456', got '%s'", env["TANGLED_SHA"])
	}
	if env["TANGLED_COMMIT_SHA"] != "abc123def456" {
		t.Errorf("Expected TANGLED_COMMIT_SHA='abc123def456', got '%s'", env["TANGLED_COMMIT_SHA"])
	}

	// Check repo variables
	if env["TANGLED_REPO_KNOT"] != "example.com" {
		t.Errorf("Expected TANGLED_REPO_KNOT='example.com', got '%s'", env["TANGLED_REPO_KNOT"])
	}
	if env["TANGLED_REPO_DID"] != "did:plc:user123" {
		t.Errorf("Expected TANGLED_REPO_DID='did:plc:user123', got '%s'", env["TANGLED_REPO_DID"])
	}
	if env["TANGLED_REPO_NAME"] != "my-repo" {
		t.Errorf("Expected TANGLED_REPO_NAME='my-repo', got '%s'", env["TANGLED_REPO_NAME"])
	}
	if env["TANGLED_REPO_DEFAULT_BRANCH"] != "main" {
		t.Errorf("Expected TANGLED_REPO_DEFAULT_BRANCH='main', got '%s'", env["TANGLED_REPO_DEFAULT_BRANCH"])
	}
	if env["TANGLED_REPO_URL"] != "https://example.com/did:plc:boltless" {
		t.Errorf("Expected TANGLED_REPO_URL='https://example.com/did:plc:boltless', got '%s'", env["TANGLED_REPO_URL"])
	}
}

func TestPipelineEnvVars_PushTag(t *testing.T) {
	tr := &tangled.Pipeline_TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: &tangled.Pipeline_PushTriggerData{
			NewSha: "abc123def456",
			OldSha: "000000000000",
			Ref:    "refs/tags/v1.2.3",
		},
		Repo: &tangled.Pipeline_TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}
	id := PipelineId("123123")
	env := PipelineEnvVars(tr, id)

	if env["TANGLED_REF"] != "refs/tags/v1.2.3" {
		t.Errorf("Expected TANGLED_REF='refs/tags/v1.2.3', got '%s'", env["TANGLED_REF"])
	}
	if env["TANGLED_REF_NAME"] != "v1.2.3" {
		t.Errorf("Expected TANGLED_REF_NAME='v1.2.3', got '%s'", env["TANGLED_REF_NAME"])
	}
	if env["TANGLED_REF_TYPE"] != "tag" {
		t.Errorf("Expected TANGLED_REF_TYPE='tag', got '%s'", env["TANGLED_REF_TYPE"])
	}
}

func TestPipelineEnvVars_PullRequest(t *testing.T) {
	tr := &tangled.Pipeline_TriggerMetadata{
		Kind: string(workflow.TriggerKindPullRequest),
		PullRequest: &tangled.Pipeline_PullRequestTriggerData{
			SourceBranch: "feature-branch",
			TargetBranch: "main",
			SourceSha:    "pr-sha-789",
		},
		Repo: &tangled.Pipeline_TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}
	id := PipelineId("123123")
	env := PipelineEnvVars(tr, id)

	// Check ref variables for PR
	if env["TANGLED_REF"] != "refs/heads/feature-branch" {
		t.Errorf("Expected TANGLED_REF='refs/heads/feature-branch', got '%s'", env["TANGLED_REF"])
	}
	if env["TANGLED_REF_NAME"] != "feature-branch" {
		t.Errorf("Expected TANGLED_REF_NAME='feature-branch', got '%s'", env["TANGLED_REF_NAME"])
	}
	if env["TANGLED_REF_TYPE"] != "branch" {
		t.Errorf("Expected TANGLED_REF_TYPE='branch', got '%s'", env["TANGLED_REF_TYPE"])
	}

	// Check SHA variables
	if env["TANGLED_SHA"] != "pr-sha-789" {
		t.Errorf("Expected TANGLED_SHA='pr-sha-789', got '%s'", env["TANGLED_SHA"])
	}
	if env["TANGLED_COMMIT_SHA"] != "pr-sha-789" {
		t.Errorf("Expected TANGLED_COMMIT_SHA='pr-sha-789', got '%s'", env["TANGLED_COMMIT_SHA"])
	}

	// Check PR-specific variables
	if env["TANGLED_PIPELINE_SOURCE_BRANCH"] != "feature-branch" {
		t.Errorf("Expected TANGLED_PIPELINE_SOURCE_BRANCH='feature-branch', got '%s'", env["TANGLED_PIPELINE_SOURCE_BRANCH"])
	}
	if env["TANGLED_PIPELINE_TARGET_BRANCH"] != "main" {
		t.Errorf("Expected TANGLED_PIPELINE_TARGET_BRANCH='main', got '%s'", env["TANGLED_PIPELINE_TARGET_BRANCH"])
	}
	if env["TANGLED_PR_SOURCE_BRANCH"] != "feature-branch" {
		t.Errorf("Expected TANGLED_PR_SOURCE_BRANCH='feature-branch', got '%s'", env["TANGLED_PR_SOURCE_BRANCH"])
	}
	if env["TANGLED_PR_TARGET_BRANCH"] != "main" {
		t.Errorf("Expected TANGLED_PR_TARGET_BRANCH='main', got '%s'", env["TANGLED_PR_TARGET_BRANCH"])
	}
	if env["TANGLED_PR_SOURCE_SHA"] != "pr-sha-789" {
		t.Errorf("Expected TANGLED_PR_SOURCE_SHA='pr-sha-789', got '%s'", env["TANGLED_PR_SOURCE_SHA"])
	}
}

func TestPipelineEnvVars_SourceRepo(t *testing.T) {
	sourceRepoDid := "did:plc:fork"
	tr := &tangled.Pipeline_TriggerMetadata{
		Kind: string(workflow.TriggerKindPullRequest),
		PullRequest: &tangled.Pipeline_PullRequestTriggerData{
			SourceBranch: "feature-branch",
			TargetBranch: "main",
			SourceSha:    "pr-sha-789",
		},
		Repo: &tangled.Pipeline_TriggerRepo{
			Knot:    "target.example.com",
			Did:     "did:plc:user123",
			Repo:    sp("target-repo"),
			RepoDid: sp("did:plc:target"),
		},
		SourceRepo: &sourceRepoDid,
	}
	sourceRepo := &tangled.Pipeline_TriggerRepo{
		Knot:          "fork.example.com",
		Did:           "did:plc:user456",
		Repo:          sp("fork-repo"),
		RepoDid:       &sourceRepoDid,
		DefaultBranch: "feature-branch",
	}
	id := PipelineId("123123")

	env := PipelineEnvVarsForSource(tr, id, sourceRepo)

	if env["TANGLED_PIPELINE_SOURCE"] != sourceRepoDid {
		t.Errorf("Expected TANGLED_PIPELINE_SOURCE='%s', got '%s'", sourceRepoDid, env["TANGLED_PIPELINE_SOURCE"])
	}
	if env["TANGLED_REPO_URL"] != "https://fork.example.com/did:plc:fork" {
		t.Errorf("Expected TANGLED_REPO_URL to point at source repo, got '%s'", env["TANGLED_REPO_URL"])
	}
	if env["TANGLED_REPO_REPO_DID"] != sourceRepoDid {
		t.Errorf("Expected TANGLED_REPO_REPO_DID='%s', got '%s'", sourceRepoDid, env["TANGLED_REPO_REPO_DID"])
	}
}

func TestPipelineEnvVars_ManualWithInputs(t *testing.T) {
	tr := &tangled.Pipeline_TriggerMetadata{
		Kind: string(workflow.TriggerKindManual),
		Manual: &tangled.Pipeline_ManualTriggerData{
			Sha: "manualsha789",
			Inputs: []*tangled.Pipeline_Pair{
				{Key: "version", Value: "1.0.0"},
				{Key: "environment", Value: "production"},
			},
		},
		Repo: &tangled.Pipeline_TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}
	id := PipelineId("123123")
	env := PipelineEnvVars(tr, id)

	// Check manual input variables
	if env["TANGLED_INPUT_VERSION"] != "1.0.0" {
		t.Errorf("Expected TANGLED_INPUT_VERSION='1.0.0', got '%s'", env["TANGLED_INPUT_VERSION"])
	}
	if env["TANGLED_INPUT_ENVIRONMENT"] != "production" {
		t.Errorf("Expected TANGLED_INPUT_ENVIRONMENT='production', got '%s'", env["TANGLED_INPUT_ENVIRONMENT"])
	}

	// Manual triggers carry the explicit SHA
	if env["TANGLED_SHA"] != "manualsha789" {
		t.Errorf("Expected TANGLED_SHA='manualsha789', got '%s'", env["TANGLED_SHA"])
	}
	if env["TANGLED_COMMIT_SHA"] != "manualsha789" {
		t.Errorf("Expected TANGLED_COMMIT_SHA='manualsha789', got '%s'", env["TANGLED_COMMIT_SHA"])
	}
	// No ref was supplied, so ref vars stay unset
	if _, ok := env["TANGLED_REF"]; ok {
		t.Error("Manual trigger without a ref should not have TANGLED_REF")
	}
}

func TestPipelineEnvVars_DevMode(t *testing.T) {
	tr := &tangled.Pipeline_TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: &tangled.Pipeline_PushTriggerData{
			NewSha: "abc123",
			Ref:    "refs/heads/main",
		},
		Repo: &tangled.Pipeline_TriggerRepo{
			Knot:    "localhost:3000",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}
	id := PipelineId("123123")
	env := PipelineEnvVars(tr, id)

	expectedURL := "http://localhost:3000/did:plc:boltless"
	if env["TANGLED_REPO_URL"] != expectedURL {
		t.Errorf("Expected TANGLED_REPO_URL='%s', got '%s'", expectedURL, env["TANGLED_REPO_URL"])
	}
}

func TestPipelineEnvVars_NilTrigger(t *testing.T) {
	id := PipelineId("123123")
	env := PipelineEnvVars(nil, id)

	if env != nil {
		t.Error("Expected nil env for nil trigger")
	}
}

func TestPipelineEnvVars_NilPushData(t *testing.T) {
	tr := &tangled.Pipeline_TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: nil,
		Repo: &tangled.Pipeline_TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}
	id := PipelineId("123123")
	env := PipelineEnvVars(tr, id)

	// Should still have repo variables
	if env["TANGLED_REPO_KNOT"] != "example.com" {
		t.Errorf("Expected TANGLED_REPO_KNOT='example.com', got '%s'", env["TANGLED_REPO_KNOT"])
	}

	// Should not have ref/sha variables
	if _, ok := env["TANGLED_REF"]; ok {
		t.Error("Should not have TANGLED_REF when push data is nil")
	}
}

func TestPipelineEnvVars_Schedule(t *testing.T) {
	id := PipelineId("pipeline")
	tr := &tangled.Pipeline_TriggerMetadata{
		Kind: string(workflow.TriggerKindSchedule),
		Schedule: &tangled.Pipeline_ScheduleTriggerData{
			Sha:         "scheduledsha123",
			Ref:         "refs/heads/main",
			ScheduledAt: "2026-08-10T09:00:00Z",
		},
		Repo: &tangled.Pipeline_TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			RepoDid: sp("did:plc:boltless"),
		},
	}

	env := PipelineEnvVars(tr, id)
	expected := map[string]string{
		"TANGLED_PIPELINE_KIND": "schedule",
		"TANGLED_REF":           "refs/heads/main",
		"TANGLED_REF_NAME":      "main",
		"TANGLED_REF_TYPE":      "branch",
		"TANGLED_SHA":           "scheduledsha123",
		"TANGLED_COMMIT_SHA":    "scheduledsha123",
		"TANGLED_SCHEDULED_AT":  "2026-08-10T09:00:00Z",
	}
	for key, value := range expected {
		if env[key] != value {
			t.Errorf("%s = %q, want %q", key, env[key], value)
		}
	}
}

func TestRunIdentityRepositoryIsTheRunRepo(t *testing.T) {
	// a manual trigger may name any source repo; the claim still describes the
	// repository the run was recorded under
	tr := &tangled.Pipeline_TriggerMetadata{
		Kind: string(workflow.TriggerKindManual),
		Repo: &tangled.Pipeline_TriggerRepo{RepoDid: sp("did:plc:source")},
		Manual: &tangled.Pipeline_ManualTriggerData{
			Sha: "1111111111111111111111111111111111111111",
		},
	}

	id := RunIdentityFor(tr, "did:plc:target")
	if id.Repository != "did:plc:target" {
		t.Fatalf("repository = %q, want the run's own repository", id.Repository)
	}
	if id.SHA != tr.Manual.Sha {
		t.Fatalf("sha = %q, want the commit the run targets", id.SHA)
	}
	if id.Ref != "" {
		t.Fatalf("ref = %q, want none for a manual trigger", id.Ref)
	}
}

func TestRunIdentitySignsOnlyServerResolvedRefs(t *testing.T) {
	sha := "2222222222222222222222222222222222222222"
	cases := []struct {
		name string
		tr   *tangled.Pipeline_TriggerMetadata
		want string
	}{
		{
			name: "push keeps the ref the knot reported",
			tr: &tangled.Pipeline_TriggerMetadata{
				Kind: string(workflow.TriggerKindPush),
				Push: &tangled.Pipeline_PushTriggerData{Ref: "refs/heads/main", NewSha: sha},
			},
			want: "refs/heads/main",
		},
		{
			name: "schedule keeps the default branch spindle resolved",
			tr: &tangled.Pipeline_TriggerMetadata{
				Kind:     string(workflow.TriggerKindSchedule),
				Schedule: &tangled.Pipeline_ScheduleTriggerData{Ref: "refs/heads/main", Sha: sha},
			},
			want: "refs/heads/main",
		},
		{
			name: "manual ref the trigger verified reaches a claim",
			tr: &tangled.Pipeline_TriggerMetadata{
				Kind:   string(workflow.TriggerKindManual),
				Manual: &tangled.Pipeline_ManualTriggerData{Ref: sp("refs/heads/main"), Sha: sha},
			},
			want: "refs/heads/main",
		},
		{
			name: "manual run without a ref stays claimless",
			tr: &tangled.Pipeline_TriggerMetadata{
				Kind:   string(workflow.TriggerKindManual),
				Manual: &tangled.Pipeline_ManualTriggerData{Sha: sha},
			},
			want: "",
		},
		{
			name: "pull request branch never reaches a claim",
			tr: &tangled.Pipeline_TriggerMetadata{
				Kind:        string(workflow.TriggerKindPullRequest),
				PullRequest: &tangled.Pipeline_PullRequestTriggerData{SourceBranch: "main", TargetBranch: "main", SourceSha: sha},
			},
			want: "",
		},
	}

	for _, tt := range cases {
		t.Run(tt.name, func(t *testing.T) {
			if got := RunIdentityFor(tt.tr, "did:plc:repo").Ref; got != tt.want {
				t.Fatalf("ref = %q, want %q", got, tt.want)
			}
		})
	}
}
