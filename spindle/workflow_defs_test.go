package spindle

import (
	"errors"
	"fmt"
	"testing"

	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/xrpc"
)

func TestWorkflowDefinitionsAreCachedAndRateLimitedPerRepo(t *testing.T) {
	var c workflowDefCache
	loads := 0
	load := func() ([]*models.WorkflowDefinition, error) {
		loads++
		return []*models.WorkflowDefinition{{ID: "ci"}}, nil
	}

	for range 20 {
		if _, err := c.list("did:plc:repo", "HEAD", load); err != nil {
			t.Fatal(err)
		}
	}
	if loads != 1 {
		t.Fatalf("%d loads for 20 reads of the same ref, want 1", loads)
	}

	// every uncached ref is a git fetch, so this trips the busy limit
	var busy error
	for i := range 10 {
		if _, err := c.list("did:plc:repo", fmt.Sprintf("refs/heads/b%d", i), load); err != nil {
			busy = err
			break
		}
	}
	if !errors.Is(busy, xrpc.ErrDefinitionsBusy) {
		t.Fatalf("10 uncached reads of one repo in a row ended with %v, want ErrDefinitionsBusy", busy)
	}
	if _, err := c.list("did:plc:otherrepo", "HEAD", load); err != nil {
		t.Fatalf("another repo was refused after the first one got busy: %v", err)
	}
}
