package spindle

import (
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/hashicorp/golang-lru/v2/expirable"
	"golang.org/x/time/rate"

	"tangled.org/core/api/tangled"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/xrpc"
)

const (
	// commits never change, refs can move, so only refs get the short ttl
	workflowDefCommitTTL = 10 * time.Minute
	workflowDefRefTTL    = 10 * time.Second
	workflowDefCacheSize = 512
	workflowDefLoadsPerSecond = 1
	workflowDefLoadBurst      = 5
)

// every miss is a git fetch under the same lock pushes take, so cache the answers
type workflowDefCache struct {
	once     sync.Once
	mu       sync.Mutex
	byRef    *expirable.LRU[string, []*models.WorkflowDefinition]
	byCommit *expirable.LRU[string, *tangled.CiDescribeWorkflowDefinition_Output]
	limits   *expirable.LRU[syntax.DID, *rate.Limiter]
}

func (c *workflowDefCache) init() {
	c.byRef = expirable.NewLRU[string, []*models.WorkflowDefinition](workflowDefCacheSize, nil, workflowDefRefTTL)
	c.byCommit = expirable.NewLRU[string, *tangled.CiDescribeWorkflowDefinition_Output](workflowDefCacheSize, nil, workflowDefCommitTTL)
	c.limits = expirable.NewLRU[syntax.DID, *rate.Limiter](workflowDefCacheSize, nil, time.Minute)
}

func (c *workflowDefCache) allow(repo syntax.DID) bool {
	c.mu.Lock()
	defer c.mu.Unlock()
	limiter, ok := c.limits.Get(repo)
	if !ok {
		limiter = rate.NewLimiter(workflowDefLoadsPerSecond, workflowDefLoadBurst)
		c.limits.Add(repo, limiter)
	}
	return limiter.Allow()
}

func (c *workflowDefCache) list(repo syntax.DID, ref string, load func() ([]*models.WorkflowDefinition, error)) ([]*models.WorkflowDefinition, error) {
	c.once.Do(c.init)
	key := repo.String() + "\x00" + ref
	if defs, ok := c.byRef.Get(key); ok {
		return defs, nil
	}
	if !c.allow(repo) {
		return nil, xrpc.ErrDefinitionsBusy
	}
	defs, err := load()
	if err == nil {
		c.byRef.Add(key, defs)
	}
	return defs, err
}

func (c *workflowDefCache) describe(repo, source syntax.DID, sha string, load func() (*tangled.CiDescribeWorkflowDefinition_Output, error)) (*tangled.CiDescribeWorkflowDefinition_Output, error) {
	c.once.Do(c.init)
	key := repo.String() + "\x00" + source.String() + "\x00" + sha
	if out, ok := c.byCommit.Get(key); ok {
		return out, nil
	}
	if !c.allow(repo) {
		return nil, xrpc.ErrDefinitionsBusy
	}
	out, err := load()
	if err == nil {
		c.byCommit.Add(key, out)
	}
	return out, err
}
