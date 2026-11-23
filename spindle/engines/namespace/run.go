package namespace

import (
	"context"
	"errors"
	"fmt"
	"sync"
	"time"

	"tangled.org/core/spindle/engine"
	"tangled.org/core/spindle/engines/namespace/nsapi"
	"tangled.org/core/spindle/models"
)

type outcome uint8

const (
	unfinished outcome = iota
	succeeded
	failed
	canceled
)

func stepOutcome(ctx context.Context, err error, code int32) outcome {
	switch {
	case err == nil && code == 0 && ctx.Err() == nil:
		return succeeded
	case errors.Is(ctx.Err(), context.Canceled):
		return canceled
	}
	return failed
}

type run struct {
	token   nsapi.Token
	inst    nsapi.Instance
	queued  time.Duration
	plan    plan
	outcome outcome
}

func (r *run) finishStep(last bool, o outcome) {
	if o == succeeded && !last {
		return
	}
	r.outcome = o
}

func (r run) endsAsJob() bool { return r.plan.host.runsContainer() && r.plan.cache.any() }

func (r run) keepsCache() bool { return r.plan.cache.keepAfter(r.outcome) }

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

func (rs *runs) finishStep(wid models.WorkflowId, last bool, o outcome) {
	rs.mu.Lock()
	defer rs.mu.Unlock()
	if r, ok := rs.byID[wid.String()]; ok {
		r.finishStep(last, o)
	}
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
