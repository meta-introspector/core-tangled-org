//go:build torture

package spindle

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"gopkg.in/yaml.v3"
	"tangled.org/core/api/tangled"
	"tangled.org/core/spindle/engine"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/quota"
	"tangled.org/core/spindle/secrets"
)

// runs no code. a step is a list of commands split by ';':
//
//	sleep 200ms   log 1048576   lines 10000   fail   hang
//
// so every number it produces is about spindle's bookkeeping, not a workload
type tortureEngine struct {
	slots   *engine.SemaphoreSlotter
	timeout time.Duration

	running atomic.Int64
	peak    atomic.Int64
	started atomic.Int64
	ended   atomic.Int64

	mu sync.Mutex
	// owner of every workflow in the order they started, for fairness
	order []string
}

func newTortureEngine() *tortureEngine {
	return &tortureEngine{slots: engine.NewSemaphoreSlotter(0), timeout: 5 * time.Minute}
}

type tortureStep struct {
	name    string
	command string
}

func (s tortureStep) Name() string          { return s.name }
func (s tortureStep) Command() string       { return s.command }
func (s tortureStep) Kind() models.StepKind { return models.StepKindUser }

func (e *tortureEngine) InitWorkflow(twf tangled.Pipeline_Workflow, tpl tangled.Pipeline) (*models.Workflow, error) {
	var spec struct {
		Steps []struct {
			Name    string `yaml:"name"`
			Command string `yaml:"command"`
		} `yaml:"steps"`
	}
	if err := yaml.Unmarshal([]byte(twf.Raw), &spec); err != nil {
		return nil, err
	}
	md := tpl.TriggerMetadata
	if md == nil || md.Repo == nil || md.Repo.Did == "" {
		return nil, errors.New("missing owner in trigger metadata")
	}
	wf := &models.Workflow{Name: twf.Name, OwnerDID: md.Repo.Did, RepoDID: md.Repo.Did}
	if md.Repo.RepoDid != nil {
		wf.RepoDID = *md.Repo.RepoDid
	}
	for _, s := range spec.Steps {
		wf.Steps = append(wf.Steps, tortureStep{name: s.Name, command: s.Command})
	}
	return wf, nil
}

func (e *tortureEngine) SetupWorkflow(_ context.Context, _ models.WorkflowId, wf *models.Workflow, _ models.WorkflowLogger) error {
	e.started.Add(1)
	if n := e.running.Add(1); n > e.peak.Load() {
		e.peak.Store(n)
	}
	e.mu.Lock()
	e.order = append(e.order, wf.OwnerDID)
	e.mu.Unlock()
	return nil
}

func (e *tortureEngine) WorkflowTimeout() time.Duration { return e.timeout }

func (e *tortureEngine) AcquireWorkflowSlot(ctx context.Context, wid models.WorkflowId, wf *models.Workflow, mode engine.AcquireMode) (engine.WorkflowSlot, error) {
	return e.slots.AcquireWorkflowSlot(ctx, wid, wf, mode)
}

func (e *tortureEngine) DestroyWorkflow(context.Context, models.WorkflowId) error {
	e.running.Add(-1)
	e.ended.Add(1)
	return nil
}

func (e *tortureEngine) QuotaResources(*models.Workflow) quota.Resources {
	return quota.Resources{quota.ResourceWorkflows: 1}
}

func (e *tortureEngine) RunStep(ctx context.Context, _ models.WorkflowId, w *models.Workflow, idx int, _ []secrets.UnlockedSecret, wfLogger models.WorkflowLogger) error {
	out := wfLogger.DataWriter(idx, "stdout")
	for _, command := range strings.Split(w.Steps[idx].Command(), ";") {
		verb, arg, _ := strings.Cut(strings.TrimSpace(command), " ")
		switch verb {
		case "sleep":
			d, err := time.ParseDuration(arg)
			if err != nil {
				return err
			}
			if err := sleepCtx(ctx, d); err != nil {
				return err
			}
		case "log":
			n, err := strconv.Atoi(arg)
			if err != nil {
				return err
			}
			chunk := bytes.Repeat([]byte("x"), 4095)
			chunk = append(chunk, '\n')
			for n > 0 {
				if _, err := out.Write(chunk[:min(n, len(chunk))]); err != nil {
					return err
				}
				n -= len(chunk)
			}
		case "lines":
			n, err := strconv.Atoi(arg)
			if err != nil {
				return err
			}
			for i := range n {
				if _, err := fmt.Fprintf(out, "line %d\n", i); err != nil {
					return err
				}
			}
		case "fail":
			return errors.New("torture step failed on purpose")
		case "hang":
			<-ctx.Done()
			return ctx.Err()
		case "":
		default:
			return fmt.Errorf("unknown torture command %q", verb)
		}
	}
	return nil
}

func (e *tortureEngine) startOrder() []string {
	e.mu.Lock()
	defer e.mu.Unlock()
	return append([]string(nil), e.order...)
}
