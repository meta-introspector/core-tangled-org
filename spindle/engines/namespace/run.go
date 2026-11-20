package namespace

import (
	"fmt"
	"sync"
	"time"

	"tangled.org/core/spindle/engine"
	"tangled.org/core/spindle/engines/namespace/nsapi"
	"tangled.org/core/spindle/models"
)

type run struct {
	token  nsapi.Token
	inst   nsapi.Instance
	queued time.Duration
	plan   plan
}

type runs struct {
	mu   sync.Mutex
	byID map[string]*run
}

func (rs *runs) start(wid models.WorkflowId, r run) {
	rs.mu.Lock()
	defer rs.mu.Unlock()
	rs.byID[wid.String()] = &r
}

func (rs *runs) get(wid models.WorkflowId) (run, error) {
	rs.mu.Lock()
	defer rs.mu.Unlock()
	r, ok := rs.byID[wid.String()]
	if !ok {
		return run{}, engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonRuntimeFailed,
			fmt.Errorf("Workflow `%s` has no instance.", wid))
	}
	return *r, nil
}

func (rs *runs) end(wid models.WorkflowId) (run, bool) {
	rs.mu.Lock()
	defer rs.mu.Unlock()
	r, ok := rs.byID[wid.String()]
	if !ok {
		return run{}, false
	}
	delete(rs.byID, wid.String())
	return *r, true
}
