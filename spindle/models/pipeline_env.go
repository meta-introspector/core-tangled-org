package models

import (
	"strings"

	"github.com/go-git/go-git/v5/plumbing"
	"tangled.org/core/workflow"
)

// IDTokenEnvVar is the variable a run's ID token reaches its steps as. It is
// delivered like a secret, never through the CI env the workflow can name.
const IDTokenEnvVar = "TANGLED_ID_TOKEN"

// only the clone step reads it, from env so it stays out of the command text
const CloneTokenEnvVar = "TANGLED_CLONE_TOKEN"

// RunIdentity is the run-scoped identity the spindle vouches for in a minted ID
// token. Ref stays empty unless the server resolved it: a pull request ref is
// the caller's own claim, so it is never signed, and a manual ref is signed only
// once the trigger verified the ref's history contains the run's sha.
type RunIdentity struct {
	Repository string
	Ref        string
	SHA        string
	Actor      string
}

// RunIdentityFor projects the run record into ID token claims. repository is the
// run's own repository, never the source a fork or a manual trigger names.
func RunIdentityFor(tr *workflow.TriggerMetadata, repository string) RunIdentity {
	identity := RunIdentity{Repository: repository}
	if tr == nil {
		return identity
	}
	if tr.Actor != nil {
		identity.Actor = *tr.Actor
	}

	switch workflow.TriggerKind(tr.Kind) {
	case workflow.TriggerKindPush:
		// the knot recorded this ref and the commit it moved to
		if tr.Push != nil {
			identity.Ref = tr.Push.Ref
			identity.SHA = tr.Push.NewSha
		}

	case workflow.TriggerKindSchedule:
		// spindle resolved the default branch from the knot
		if tr.Schedule != nil {
			identity.Ref = tr.Schedule.Ref
			identity.SHA = tr.Schedule.Sha
		}

	case workflow.TriggerKindPullRequest:
		if tr.PullRequest != nil {
			identity.SHA = tr.PullRequest.SourceSha
		}

	case workflow.TriggerKindManual:
		if tr.Manual != nil {
			identity.SHA = tr.Manual.Sha
			// the trigger verified this ref contains the sha
			if tr.Manual.Ref != nil {
				identity.Ref = *tr.Manual.Ref
			}
		}
	}
	return identity
}

// PipelineEnvVars builds the standard CI environment variables for a pipeline
func PipelineEnvVars(tr *workflow.TriggerMetadata, pipelineId PipelineId) map[string]string {
	return PipelineEnvVarsForSource(tr, pipelineId, nil)
}

func PipelineEnvVarsForSource(tr *workflow.TriggerMetadata, pipelineId PipelineId, sourceRepo *workflow.TriggerRepo) map[string]string {
	if tr == nil {
		return nil
	}

	env := make(map[string]string)

	// standard CI env vars
	env["CI"] = "true"

	env["TANGLED_PIPELINE_ID"] = pipelineId.String()
	env["TANGLED_PIPELINE_KIND"] = tr.Kind

	if tr.SourceRepo != nil && *tr.SourceRepo != "" {
		env["TANGLED_PIPELINE_SOURCE"] = *tr.SourceRepo
	} else if tr.Repo != nil && tr.Repo.RepoDid != nil {
		env["TANGLED_PIPELINE_SOURCE"] = *tr.Repo.RepoDid
	}

	// prefer source repo, e.g. if this is a wf running on a fork
	repoInfo := tr.Repo
	if sourceRepo != nil {
		repoInfo = sourceRepo
	}
	if repoInfo != nil {
		env["TANGLED_REPO_KNOT"] = repoInfo.Knot
		env["TANGLED_REPO_DID"] = repoInfo.Did
		if repoInfo.Repo != nil {
			env["TANGLED_REPO_NAME"] = *repoInfo.Repo
		}
		if repoInfo.RepoDid != nil {
			env["TANGLED_REPO_REPO_DID"] = *repoInfo.RepoDid
		}
		env["TANGLED_REPO_DEFAULT_BRANCH"] = repoInfo.DefaultBranch
		env["TANGLED_REPO_URL"] = BuildRepoURL(repoInfo)
	}

	switch workflow.TriggerKind(tr.Kind) {
	case workflow.TriggerKindPush:
		if tr.Push != nil {
			refName := plumbing.ReferenceName(tr.Push.Ref)
			refType := "branch"
			if refName.IsTag() {
				refType = "tag"
			}

			env["TANGLED_REF"] = tr.Push.Ref
			env["TANGLED_REF_NAME"] = refName.Short()
			env["TANGLED_REF_TYPE"] = refType
			env["TANGLED_SHA"] = tr.Push.NewSha
			env["TANGLED_COMMIT_SHA"] = tr.Push.NewSha
		}

	case workflow.TriggerKindPullRequest:
		if tr.PullRequest != nil {
			// for PRs, ref is the source branch, which older patches and fork pulls don't have
			if tr.PullRequest.SourceBranch != "" {
				env["TANGLED_REF"] = "refs/heads/" + tr.PullRequest.SourceBranch
				env["TANGLED_REF_NAME"] = tr.PullRequest.SourceBranch
				env["TANGLED_REF_TYPE"] = "branch"
			}
			env["TANGLED_SHA"] = tr.PullRequest.SourceSha
			env["TANGLED_COMMIT_SHA"] = tr.PullRequest.SourceSha

			// PR-specific env vars
			env["TANGLED_PIPELINE_SOURCE_BRANCH"] = tr.PullRequest.SourceBranch
			env["TANGLED_PIPELINE_TARGET_BRANCH"] = tr.PullRequest.TargetBranch
			env["TANGLED_PR_SOURCE_BRANCH"] = tr.PullRequest.SourceBranch
			env["TANGLED_PR_TARGET_BRANCH"] = tr.PullRequest.TargetBranch
			env["TANGLED_PR_SOURCE_SHA"] = tr.PullRequest.SourceSha

			if tr.PullRequest.Pull != nil {
				env["TANGLED_PR_AT_URI"] = *tr.PullRequest.Pull
			}
		}

	case workflow.TriggerKindManual:
		if tr.Manual != nil {
			env["TANGLED_SHA"] = tr.Manual.Sha
			env["TANGLED_COMMIT_SHA"] = tr.Manual.Sha
			if tr.Manual.Ref != nil && *tr.Manual.Ref != "" {
				refName := plumbing.ReferenceName(*tr.Manual.Ref)
				refType := "branch"
				if refName.IsTag() {
					refType = "tag"
				}
				env["TANGLED_REF"] = *tr.Manual.Ref
				env["TANGLED_REF_NAME"] = refName.Short()
				env["TANGLED_REF_TYPE"] = refType
			}
			// include manual inputs if present
			for _, pair := range tr.Manual.Inputs {
				env["TANGLED_INPUT_"+strings.ToUpper(pair.Key)] = pair.Value
			}
		}

	case workflow.TriggerKindSchedule:
		if tr.Schedule != nil {
			refName := plumbing.ReferenceName(tr.Schedule.Ref)
			env["TANGLED_REF"] = tr.Schedule.Ref
			env["TANGLED_REF_NAME"] = refName.Short()
			env["TANGLED_REF_TYPE"] = "branch"
			env["TANGLED_SHA"] = tr.Schedule.Sha
			env["TANGLED_COMMIT_SHA"] = tr.Schedule.Sha
			env["TANGLED_SCHEDULED_AT"] = tr.Schedule.ScheduledAt
		}
	}
	return env
}
