package models

import (
	"context"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

type Pipeline struct {
	RepoDid   syntax.DID
	Workflows map[Engine][]Workflow
	// whether the code being ran was checked out from RepoDid itself
	TrustedSource bool
	RepoPrivate   bool
	// used to resolve cache hash files against the checkout the workflow builds
	TriggerMetadata *workflow.TriggerMetadata
	OpenSecrets     func(context.Context) ([]secrets.UnlockedSecret, error)
	CheckAuthority  func(context.Context) error
	// mint after slot acquisition, unrecordable runs return ("", nil), errors abort the workflow
	MintIDToken func(workflowTimeBudget time.Duration, audience, engine string) (string, error)
	// minted after the slot is taken, like MintIDToken. nil when the spindle has no attic
	GrantNixCache func(ctx context.Context, wid WorkflowId, workflowTimeBudget time.Duration) (*NixCacheGrant, error)
	// the knot caps a token at five minutes, so mint it right before the clone
	MintCloneToken func(ctx context.Context) (string, error)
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
	TrustedSource  bool
	RepoPrivate    bool
	NixCache       *NixCacheGrant
	EngineIDToken  string
	CheckAuthority func(context.Context) error
	MintCloneToken func(context.Context) (string, error)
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

type DebugRun struct {
	Repo, Owner syntax.DID
	Private     bool
}
