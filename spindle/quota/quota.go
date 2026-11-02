package quota

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"math"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"
)

type Scope string

const (
	ScopeUser Scope = "user"
	ScopeRepo Scope = "repo"
)

const (
	ResourceCacheStorageBytes = "cache_storage_bytes"
	ResourceWorkflows         = "workflows"
	ResourceVCPUs             = "vcpus"
	ResourceMemoryMiB         = "memory_mib"
	ResourceDiskMiB           = "disk_mib"
	ResourceWebhooks          = "webhooks"

	ResourceWorkflowVCPUs     = "workflow_vcpus"
	ResourceWorkflowMemoryMiB = "workflow_memory_mib"
	ResourceWorkflowDiskMiB   = "workflow_disk_mib"
)

// a per-workflow limit caps how much one workflow can ask for. it's never added up across workflows or reserved
var WorkflowLimits = map[string]string{
	ResourceWorkflowVCPUs:     ResourceVCPUs,
	ResourceWorkflowMemoryMiB: ResourceMemoryMiB,
	ResourceWorkflowDiskMiB:   ResourceDiskMiB,
}

const (
	MaxResourcePairs    = 16
	MaxResourceKeyBytes = 64
	MaxResourceAmount   = int64(1 << 62)
	MaxNixReferences    = 1024
)

type Kind string

const (
	KindWorkflow     Kind = "workflow"
	KindNixCache     Kind = "nix_cache"
	KindGenericCache Kind = "generic_cache"
)

const (
	ReasonUnlimited          = "unlimited"
	ReasonWithinLimit        = "within_limit"
	ReasonUserLimit          = "user_limit"
	ReasonRepoLimit          = "repo_limit"
	ReasonAllowedImmediately = "allowed_immediately"
)

type Identity struct {
	OwnerDID string
	RepoDID  string
}

func (i Identity) Valid() bool {
	return strings.HasPrefix(i.OwnerDID, "did:") && strings.HasPrefix(i.RepoDID, "did:")
}

type Resources = map[string]int64

type Defaults map[Scope]Resources

// NixObject is indexed when its reservation commits, not when it reserves
type NixObject struct {
	Cache     string
	StoreHash string
	StorePath string
	NarSize   int64
	// store path basenames
	References []string
}

// SoftCeiling is the hard stop behind a soft limit, for when eviction can't free anything
func SoftCeiling(limit int64) int64 {
	if limit > math.MaxInt64/2 {
		return math.MaxInt64
	}
	return 2 * limit
}

func NixCacheKey(cache, storeHash string) string {
	return cache + "/" + storeHash
}

type ReserveRequest struct {
	ID        string
	Kind      Kind
	Key       string
	Identity  Identity
	Resources Resources
	NixObject *NixObject
}

// cache an evictor trims gets soft limits: an object over a limit is refused, and nothing new goes past twice a limit
func (r ReserveRequest) Soft() bool {
	return r.NixObject != nil || r.Kind == KindGenericCache
}

type NixUseRecorder interface {
	RecordNixUse(ctx context.Context, cache string, storeHashes []string) error
}

type Reservation struct {
	ID        string
	Allowed   bool
	Temporary bool
	Reason    string
	Resource  string
	// filled in when the request alone is bigger than the limit
	Scope     Scope
	Requested int64
	Limit     int64
}

func (r Reservation) Err() error {
	if r.Limit <= 0 {
		return fmt.Errorf("%w: %s", ErrDenied, r.Reason)
	}
	return &LimitDenial{Scope: r.Scope, Resource: r.Resource, Requested: r.Requested, Limit: r.Limit}
}

// the read half of Reserve, for polling waiters that shouldn't write
type DenialChecker interface {
	CheckDenied(ctx context.Context, req ReserveRequest) (Reservation, bool, error)
}

type Lease interface {
	ID() string
	Release()
	ReleaseWithError() error
}

type ReservationStore interface {
	Reserve(ctx context.Context, req ReserveRequest) (Reservation, error)
	BeginCommit(ctx context.Context, reservationID string) error
	Commit(ctx context.Context, reservationID string) error
	Release(ctx context.Context, reservationID string) error
}

// the did is unique across repo and user axes
type Limit struct {
	DID      string
	Resource string
	Limit    int64
}

type Usage struct {
	Scope    Scope
	DID      string
	Resource string
	Used     int64
}

type MetricsSnapshot struct {
	Usage    map[Scope]map[string]float64
	Subjects map[Scope]map[string]map[string]int64
}

type Observer interface {
	RecordDecision(kind, resource string, allowed, temporary bool, reason string)
	SetWaitDepth(kind string, depth int64)
	RecordWait(kind, resource string, duration time.Duration)
}

type Store interface {
	ReservationStore
	SetLimit(ctx context.Context, did string, resource string, limit int64) error
	GetLimit(ctx context.Context, did string, resource string) (*Limit, error)
	UnsetLimit(ctx context.Context, did string, resource string) error
	ListLimits(ctx context.Context) ([]Limit, error)
	ListUsage(ctx context.Context) ([]Usage, error)
	MetricsSnapshot(ctx context.Context) (MetricsSnapshot, error)
}

func Validate(req ReserveRequest) error {
	if req.Kind != KindWorkflow && req.Kind != KindNixCache && req.Kind != KindGenericCache {
		return fmt.Errorf("invalid kind: %s", req.Kind)
	}
	if req.Key == "" {
		return errors.New("empty key")
	}
	if len(req.Resources) == 0 {
		return errors.New("empty resources")
	}
	if err := ValidateResources(req.Resources); err != nil {
		return err
	}
	if err := validateNixObject(req); err != nil {
		return err
	}
	if req.Identity.OwnerDID == "" {
		return errors.New("empty owner DID")
	}
	if req.Identity.RepoDID == "" {
		return errors.New("empty repo DID")
	}
	if !req.Identity.Valid() {
		if !strings.HasPrefix(req.Identity.OwnerDID, "did:") {
			return fmt.Errorf("invalid owner DID format: %s", req.Identity.OwnerDID)
		}
		return fmt.Errorf("invalid repo DID format: %s", req.Identity.RepoDID)
	}
	return nil
}

func validateNixObject(req ReserveRequest) error {
	obj := req.NixObject
	if obj == nil {
		return nil
	}
	if req.Kind != KindNixCache {
		return fmt.Errorf("nix object on a %s reservation", req.Kind)
	}
	if obj.Cache == "" || obj.StoreHash == "" || req.Key != NixCacheKey(obj.Cache, obj.StoreHash) {
		return fmt.Errorf("nix object %s/%s does not match key %q", obj.Cache, obj.StoreHash, req.Key)
	}
	if obj.NarSize < 0 || obj.NarSize > MaxResourceAmount {
		return fmt.Errorf("invalid nix object size: %d", obj.NarSize)
	}
	if len(req.Resources) != 1 || req.Resources[ResourceCacheStorageBytes] != obj.NarSize {
		return errors.New("nix object must reserve exactly its nar size of cache storage")
	}
	if len(obj.References) > MaxNixReferences {
		return fmt.Errorf("too many nix references: %d (max %d)", len(obj.References), MaxNixReferences)
	}
	return nil
}

func ValidateOverride(did string, resource string) error {
	if did == "" || !strings.HasPrefix(did, "did:") {
		return fmt.Errorf("invalid DID: %s", did)
	}
	if err := validateResourceName(resource); err != nil {
		return err
	}
	return nil
}

func ValidateResources(resources Resources) error {
	if len(resources) > MaxResourcePairs {
		return fmt.Errorf("too many resource pairs: %d (max %d)", len(resources), MaxResourcePairs)
	}
	for resource, amount := range resources {
		if err := validateResourceName(resource); err != nil {
			return err
		}
		if amount < 0 || amount > MaxResourceAmount {
			return fmt.Errorf("invalid resource amount for %s: %d", resource, amount)
		}
	}
	return nil
}

func validateResourceName(resource string) error {
	if resource == "" || len(resource) > MaxResourceKeyBytes || !utf8.ValidString(resource) {
		return fmt.Errorf("invalid resource: %q", resource)
	}
	// control runes break terminals and log scrapers
	for _, r := range resource {
		if unicode.IsControl(r) {
			return fmt.Errorf("invalid resource: %q", resource)
		}
	}
	return nil
}

func WorkflowReservationID(runID, owner, repoDid, rkey, name string) string {
	raw := fmt.Sprintf("%d:%s:%d:%s:%d:%s:%d:%s:%d:%s",
		len(runID), runID,
		len(owner), owner,
		len(repoDid), repoDid,
		len(rkey), rkey,
		len(name), name,
	)
	hash := sha256.Sum256([]byte(raw))
	return "workflow:" + hex.EncodeToString(hash[:])
}
