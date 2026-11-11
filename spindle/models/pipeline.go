package models

import (
	"context"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/workflow"
)

type Pipeline struct {
	RepoDid   syntax.DID
	Workflows map[Engine][]Workflow
	// whether the code being ran was checked out from RepoDid itself
	TrustedSource bool
	// used to resolve cache hash files against the checkout the workflow builds
	TriggerMetadata *workflow.TriggerMetadata
	// mint after slot acquisition, unrecordable runs return ("", nil), errors abort the workflow
	MintIDToken func(workflowTimeBudget time.Duration, audience string) (string, error)
	// minted after the slot is taken, like MintIDToken. nil when the spindle has no attic
	GrantNixCache func(ctx context.Context, wid WorkflowId, workflowTimeBudget time.Duration) (*NixCacheGrant, error)
}

func TrustedPipelineSource(metadata *workflow.TriggerMetadata, target string) bool {
	targetDid, err := syntax.ParseDID(target)
	if err != nil || metadata == nil || metadata.Repo == nil || metadata.Repo.RepoDid == nil {
		return false
	}
	checkoutDid, err := syntax.ParseDID(*metadata.Repo.RepoDid)
	if err != nil || checkoutDid != targetDid {
		return false
	}
	if metadata.SourceRepo != nil {
		sourceDid, err := syntax.ParseDID(*metadata.SourceRepo)
		if err != nil || sourceDid != checkoutDid {
			return false
		}
	}
	// a pull's head only counts as the repo's code with a source branch of the repo, and approving clears it
	if metadata.Kind == string(workflow.TriggerKindPullRequest) {
		return metadata.PullRequest != nil && metadata.PullRequest.SourceBranch != ""
	}
	return true
}

type Step interface {
	Name() string
	Command() string
	Kind() StepKind
}

type StepKind int

const (
	// steps injected by the CI runner
	StepKindSystem StepKind = iota
	// steps defined by the user in the original pipeline
	StepKindUser
)

type Workflow struct {
	Steps          []Step
	Name           string
	Data           any
	Environment    map[string]string
	OwnerDID       string
	RepoDID        string
	RunID          string
	Caches         []CacheEntry
	CacheBindings  []CacheBinding
	CacheNamespace string
	Engine         string
	Audience       string
	// whether the code being run was checked out from RepoDID itself
	TrustedSource bool
	NixCache      *NixCacheGrant
	// the run's id token for an engine that authenticates as the run, see
	// engine.EngineIDTokenAudiencer. empty for untrusted runs
	EngineIDToken string
}

type NixCacheGrant struct {
	Cache     string
	PublicKey string
	PullToken string
	// empty for untrusted runs
	PushToken string
	// raw nar bytes the run may upload. zero means no cap
	MaxUploadBytes int64
}
