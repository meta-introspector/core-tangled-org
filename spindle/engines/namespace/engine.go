package namespace

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"maps"
	"strings"
	"time"

	"github.com/avast/retry-go/v4"
	"github.com/distribution/reference"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/engine"
	"tangled.org/core/spindle/engines/namespace/nsapi"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/quota"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

const (
	Audience = "federation.namespaceapis.com"

	deadlineGrace               = 10 * time.Minute
	readyTimeout                = 10 * time.Minute
	defaultCapacityBackoffFirst = 5 * time.Second
	defaultCapacityBackoffMax   = time.Minute
	destroyTimeout              = time.Minute
	defaultJobExitTimeout       = 2 * time.Minute
	jobExitPoll                 = 2 * time.Second
	settleWindow                = 5 * time.Second
	setupStepIdx                = -1
)

var instanceGrant = nsapi.Grant{ResourceType: "instance", ResourceID: "*", Actions: []string{"create", "get", "wait", "destroy", "exec"}}

type Engine struct {
	l               *slog.Logger
	timeout         time.Duration
	defaults        defaults
	issuer          string
	dev             bool
	api             *nsapi.Client
	capacityBackoff backoff
	jobExitTimeout  time.Duration
	runs            runs
}

type backoff struct{ first, max time.Duration }

type Step struct {
	name        string
	kind        models.StepKind
	command     string
	environment map[string]string
	root        bool
}

func (s Step) Name() string                   { return s.name }
func (s Step) Command() string                { return s.command }
func (s Step) Kind() models.StepKind          { return s.kind }
func (s Step) Environment() map[string]string { return s.environment }

func New(l *slog.Logger, cfg *config.Config) (*Engine, error) {
	ns := cfg.NamespacePipelines
	shape, err := nsapi.ParseShape(ns.DefaultMachine)
	if err != nil {
		return nil, fmt.Errorf("`SPINDLE_NAMESPACE_PIPELINES_DEFAULT_MACHINE` is not valid: %w", err)
	}
	if _, err := reference.ParseNormalizedNamed(ns.DefaultImage); err != nil {
		return nil, fmt.Errorf("`SPINDLE_NAMESPACE_PIPELINES_DEFAULT_IMAGE` `%s` is not a valid image reference: %w.", ns.DefaultImage, err)
	}
	iam, err := nsapi.ParseEndpoint(ns.IAMEndpoint)
	if err != nil {
		return nil, fmt.Errorf("`SPINDLE_NAMESPACE_PIPELINES_IAM_ENDPOINT` is not valid: %w.", err)
	}
	compute, err := nsapi.ParseEndpoint(ns.ComputeEndpoint)
	if err != nil {
		return nil, fmt.Errorf("`SPINDLE_NAMESPACE_PIPELINES_COMPUTE_ENDPOINT` is not valid: %w.", err)
	}
	return &Engine{
		l:               l.With("engine", "namespace"),
		timeout:         ns.WorkflowTimeout,
		defaults:        defaults{shape: shape, image: ns.DefaultImage},
		api:             nsapi.NewClient(iam, compute),
		issuer:          cfg.OIDC.Issuer,
		dev:             cfg.Server.Dev,
		capacityBackoff: backoff{first: defaultCapacityBackoffFirst, max: defaultCapacityBackoffMax},
		jobExitTimeout:  defaultJobExitTimeout,
		runs:            runs{byID: map[string]*run{}},
	}, nil
}

func (e *Engine) MetricEngineName() string      { return "namespace" }
func (e *Engine) EngineIDTokenAudience() string { return Audience }
func (e *Engine) OwnerBilled()                  {}
func (e *Engine) QueuesItself()                 {}

func (e *Engine) QuotaResources(*models.Workflow) quota.Resources {
	return quota.Resources{quota.ResourceWorkflows: 1}
}

func (e *Engine) AcquireWorkflowSlot(ctx context.Context, wid models.WorkflowId, wf *models.Workflow, _ engine.AcquireMode) (engine.WorkflowSlot, error) {
	p, err := planOf(wf)
	if err != nil {
		return nil, err
	}
	if wf.EngineIDToken == "" {
		if !wf.TrustedSource {
			return nil, engine.ClassifiedFailure(engine.FailureClassPolicy, engine.FailureReasonConfigurationFailed,
				errors.New("Runs from outside this repository can't use its Namespace workspace.\n\nThis includes pull requests from forks."))
		}
		return nil, engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonConfigurationFailed,
			errors.New("Failed to sign an ID token for this run.\n\nWithout one, this spindle can't sign in to Namespace. Contact the spindle's operator."))
	}

	queued := time.Now()
	token, err := e.api.ExchangeOIDC(ctx, p.workspace, wf.EngineIDToken, 2*e.WorkflowTimeout()+deadlineGrace)
	if err != nil {
		return nil, e.failure(ctx, p, fmt.Sprintf("Signing in to Namespace workspace `%s` failed.", p.workspace), wf.RepoDID, err)
	}
	inst, err := e.createWhenThereIsRoom(ctx, token, p.instanceSpec(fmt.Sprintf("Tangled workflow %s", wid), wf.RepoDID, wf.Name), queued.Add(e.WorkflowTimeout()), p, wf.RepoDID)
	if err != nil {
		return nil, err
	}
	e.runs.start(wid, run{token: token, inst: inst, queued: time.Since(queued), plan: p})
	return release(func() {
		if err := e.DestroyWorkflow(context.Background(), wid); err != nil {
			e.l.Error("failed to destroy an instance its workflow never used", "wid", wid.String(), "err", err)
		}
	}), nil
}

type release func()

func (r release) Release() { r() }

func (e *Engine) createWhenThereIsRoom(ctx context.Context, token nsapi.Token, spec nsapi.InstanceSpec, until time.Time, p plan, repoDID string) (nsapi.Instance, error) {
	queueCtx, cancel := context.WithDeadline(ctx, until)
	defer cancel()
	var full *nsapi.CapacityError
	inst, err := retry.DoWithData(
		func() (nsapi.Instance, error) {
			spec.Deadline = time.Now().Add(e.WorkflowTimeout() + deadlineGrace)
			return e.api.Create(queueCtx, token, spec)
		},
		retry.Context(queueCtx),
		retry.UntilSucceeded(),
		retry.RetryIf(func(err error) bool {
			var refused *nsapi.CapacityError
			if errors.As(err, &refused) && refused.Retryable() {
				full = refused
				return true
			}
			return false
		}),
		retry.Delay(e.capacityBackoff.first),
		retry.MaxDelay(e.capacityBackoff.max),
		retry.MaxJitter(e.capacityBackoff.first),
		retry.DelayType(retry.CombineDelay(retry.BackOffDelay, retry.RandomDelay)),
		retry.LastErrorOnly(true),
	)
	settle(queueCtx, err)
	switch {
	case err == nil:
		return inst, nil
	case ctx.Err() != nil:
		return nsapi.Instance{}, ctx.Err()
	case queueCtx.Err() != nil && full != nil:
		return nsapi.Instance{}, explain(engine.ErrTimedOut,
			fmt.Sprintf("Namespace workspace `%s` had no room for `%s` within %s.", p.workspace, p.shape, e.WorkflowTimeout()),
			"Namespace said: "+full.Said())
	case queueCtx.Err() != nil:
		return nsapi.Instance{}, explain(engine.ErrTimedOut,
			fmt.Sprintf("Creating an instance in Namespace workspace `%s` didn't finish within %s.", p.workspace, e.WorkflowTimeout()))
	}
	return nsapi.Instance{}, e.failure(ctx, p, fmt.Sprintf("Creating an instance in Namespace workspace `%s` failed.", p.workspace), repoDID, err)
}

func (e *Engine) WorkflowTimeout() time.Duration { return e.timeout }

func (e *Engine) InitWorkflow(twf workflow.WorkflowSpec, tpl workflow.PipelineSpec) (*models.Workflow, error) {
	p, err := parseManifest(twf.Raw, e.defaults)
	if err != nil {
		return nil, err
	}
	md := tpl.TriggerMetadata
	if md == nil || md.Repo == nil || md.Repo.Did == "" {
		return nil, engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonRuntimeFailed,
			errors.New("The pipeline's trigger metadata has no owner DID."))
	}
	wf := &models.Workflow{
		Name:        twf.Name,
		Environment: p.environment,
		OwnerDID:    md.Repo.Did,
	}
	if clone := models.BuildCloneStep(twf, *md, e.dev); clone.Command() != "" {
		wf.Steps = append(wf.Steps, clone)
	}
	for _, s := range p.steps {
		wf.Steps = append(wf.Steps, s)
	}
	wf.Data = p
	return wf, nil
}

func (e *Engine) SetupWorkflow(ctx context.Context, wid models.WorkflowId, wf *models.Workflow, wfLogger models.WorkflowLogger) (err error) {
	p, err := planOf(wf)
	if err != nil {
		return err
	}
	setupStep := Step{name: "Start a Namespace instance", kind: models.StepKindSystem}
	wfLogger.ControlWriter(setupStepIdx, setupStep, models.StepStatusStart).Write([]byte{0})
	defer func() {
		wfLogger.EndWriter(setupStepIdx, setupStep, models.OutcomeOf(err)).Write([]byte{0})
	}()
	out := wfLogger.DataWriter(setupStepIdx, "stdout")

	r, err := e.runs.get(wid)
	if err != nil {
		return err
	}
	if r.queued >= time.Second {
		fmt.Fprintf(out, "Waited %s for room in Namespace workspace `%s`.\n", r.queued.Round(time.Second), p.workspace)
	}
	fmt.Fprintf(out, "Running in Namespace workspace `%s` on `%s` (%d vCPU, %d GB), instance `%s`.\nView this instance on Namespace: %s\n",
		p.workspace, p.shape, p.shape.VCPU, p.shape.MemoryMiB/1024, r.inst.ID, r.inst.URL)

	return e.awaitInstance(ctx, r.token, r.inst, p, wf.RepoDID)
}

func (e *Engine) awaitInstance(ctx context.Context, token nsapi.Token, inst nsapi.Instance, p plan, repoDID string) error {
	waitCtx, cancel := context.WithTimeout(ctx, readyTimeout)
	defer cancel()
	err := e.api.Wait(waitCtx, token, inst.ID, p.host.container)
	settle(waitCtx, err)
	var failed *nsapi.InstanceFailedError
	if errors.As(err, &failed) && p.host.runsContainer() && failed.Container(p.host.container) {
		reasons := make([]string, len(failed.Reasons))
		for i, r := range failed.Reasons {
			reasons[i] = r.String()
		}
		return engine.ClassifiedFailure(engine.FailureClassUser, engine.FailureReasonSetupFailed, explain(err,
			fmt.Sprintf("Image `%s` didn't start on `%s/%s`.", p.image, p.shape.OS, p.shape.Arch),
			fmt.Sprintf("Check that it exists, can be pulled, and has an `%s` variant.", p.shape.Arch),
			"Namespace gave these reasons:\n"+bullets(reasons)))
	}
	if err != nil && ctx.Err() == nil && waitCtx.Err() != nil && p.host.runsContainer() {
		return engine.ClassifiedFailure(engine.FailureClassUser, engine.FailureReasonSetupFailed, explain(err,
			fmt.Sprintf("Image `%s` didn't start on `%s/%s` within %d minutes.", p.image, p.shape.OS, p.shape.Arch, int(readyTimeout.Minutes())),
			fmt.Sprintf("Check that it has an `%s` variant and the `bash` and `sleep` commands the job container runs.", p.shape.Arch)))
	}
	if err != nil {
		return e.failure(ctx, p, fmt.Sprintf("Starting Namespace instance `%s` failed.", inst.ID), repoDID, err)
	}
	var out bytes.Buffer
	code, err := e.api.Run(waitCtx, token, inst, p.host.prepare(), &out, &out)
	if err != nil {
		return e.failure(ctx, p, fmt.Sprintf("Preparing Namespace instance `%s` failed.", inst.ID), repoDID, err)
	}
	output := strings.TrimSpace(out.String())
	switch {
	case code == 0:
		return nil
	case p.host.runsContainer() && strings.Contains(output, "bash") && strings.Contains(output, "not found"):
		return engine.ClassifiedFailure(engine.FailureClassUser, engine.FailureReasonSetupFailed, explain(nil,
			fmt.Sprintf("Image `%s` has no `bash`.", p.image),
			"Steps on Linux run with `bash -c`, so the image needs `bash` on its `PATH`."))
	}
	return engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonSetupFailed, explain(nil,
		fmt.Sprintf("Preparing `%s` on instance `%s` exited with code %d.", p.host.workspace, inst.ID, code),
		output))
}

func (e *Engine) RunStep(ctx context.Context, wid models.WorkflowId, w *models.Workflow, idx int, stepSecrets []secrets.UnlockedSecret, wfLogger models.WorkflowLogger) error {
	r, err := e.runs.get(wid)
	if err != nil {
		return err
	}
	step := w.Steps[idx]

	stdout, stderr := &lossyWriter{w: wfLogger.DataWriter(idx, "stdout")}, &lossyWriter{w: wfLogger.DataWriter(idx, "stderr")}
	code, err := e.api.Run(ctx, r.token, r.inst, stepCommand(r.plan, w, step, stepSecrets), stdout, stderr)
	settle(ctx, err)
	e.runs.finishStep(wid, idx == len(w.Steps)-1, stepOutcome(ctx, err, code))
	if lost := errors.Join(stdout.err, stderr.err); lost != nil {
		e.l.Warn("step output was lost, the step ran on", "wid", wid.String(), "step", idx, "instance", r.inst.ID, "err", lost)
	}
	switch {
	case errors.Is(ctx.Err(), context.DeadlineExceeded):
		return engine.ErrTimedOut
	case ctx.Err() != nil:
		return ctx.Err()
	case err != nil:
		return engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonRuntimeFailed,
			explain(err, fmt.Sprintf("Running the step on instance `%s` failed.", r.inst.ID), err.Error()))
	case code != 0:
		return engine.ClassifiedFailure(engine.FailureClassUser, engine.FailureReasonCommandFailed,
			fmt.Errorf("The step exited with code %d.", code))
	}
	return nil
}

type lossyWriter struct {
	w   io.Writer
	err error
}

func (l *lossyWriter) Write(p []byte) (int, error) {
	if l.err == nil {
		if _, err := l.w.Write(p); err != nil {
			l.err = err
		}
	}
	return len(p), nil
}

func stepCommand(p plan, w *models.Workflow, step models.Step, unlocked []secrets.UnlockedSecret) nsapi.Command {
	h := p.host
	if clone, ok := step.(models.CloneStep); ok {
		return h.clone(step.Command(), clone.Env(h.clonePath(p.cache.nix), unlocked))
	}
	env := maps.Clone(w.Environment)
	if env == nil {
		env = map[string]string{}
	}
	root := false
	if s, ok := step.(Step); ok {
		maps.Copy(env, s.environment)
		root = s.root
	}
	for _, s := range unlocked {
		env[s.Key] = s.Value
	}
	return h.step(step.Command(), env, root)
}

func (e *Engine) DestroyWorkflow(ctx context.Context, wid models.WorkflowId) error {
	r, ok := e.runs.end(wid)
	if !ok {
		return nil
	}
	ctx = context.WithoutCancel(ctx)
	if r.endsAsJob() && e.endJob(ctx, r) {
		return nil
	}
	ctx, cancel := context.WithTimeout(ctx, destroyTimeout)
	defer cancel()
	if err := e.api.Destroy(ctx, r.token, r.inst.ID); err != nil {
		return fmt.Errorf("Destroying Namespace instance `%s` failed; its deadline will still end it: %w", r.inst.ID, err)
	}
	return nil
}

// tell the job container how to exit, so namespace saves or drops its caches,
// then wait for the instance to stop. false means destroy it
func (e *Engine) endJob(ctx context.Context, r run) bool {
	ctx, cancel := context.WithTimeout(ctx, e.jobExitTimeout)
	defer cancel()
	keep := r.keepsCache()
	e.l.Info("ending the job container", "instance", r.inst.ID, "keep_cache", keep)
	if _, err := e.api.Run(ctx, r.token, r.inst, r.plan.host.endJob(keep), io.Discard, io.Discard); err != nil {
		e.l.Warn("couldn't end the job container, destroying its instance", "instance", r.inst.ID, "err", err)
		return false
	}
	for {
		d, err := e.api.Describe(ctx, r.token, r.inst.ID)
		if err == nil && d.Status != nsapi.StatusRunning {
			e.l.Info("the job container stopped", "instance", r.inst.ID, "status", d.Status, "reasons", d.ShutdownReasons)
			return true
		}
		select {
		case <-ctx.Done():
			e.l.Warn("the job container didn't stop, destroying its instance", "instance", r.inst.ID)
			return false
		case <-time.After(jobExitPoll):
		}
	}
}

func planOf(wf *models.Workflow) (plan, error) {
	p, ok := wf.Data.(plan)
	if !ok {
		return plan{}, engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonRuntimeFailed,
			fmt.Errorf("Workflow `%s` wasn't initialised by the namespace engine; it carries `%T`.", wf.Name, wf.Data))
	}
	return p, nil
}

func (e *Engine) failure(ctx context.Context, p plan, failed, repoDID string, err error) error {
	var (
		exchange   *nsapi.ExchangeError
		capacity   *nsapi.CapacityError
		usage      *nsapi.UsageLimitError
		platform   *nsapi.PlatformNotAllowedError
		region     *nsapi.NoRegionError
		permission *nsapi.PermissionError
		shape      *nsapi.ShapeNotOfferedError
		base       *nsapi.BaseImageNotFoundError
		pull       *nsapi.ImagePullError
	)
	user := func(reason engine.FailureReason, paragraphs ...string) error {
		return engine.ClassifiedFailure(engine.FailureClassUser, reason, explain(err, paragraphs...))
	}
	settle(ctx, err)
	ws := p.workspace
	said := "Namespace said: " + nsapi.Said(err)
	workspaceHint := "The workspace doesn't exist, or this repository can't access it. Check `namespace.workspace` in your workflow file; `nsc workspace describe` prints your `tenant_id`."
	switch {
	case ctx.Err() != nil:
		return ctx.Err()
	case errors.As(err, &exchange) && exchange.Reason == nsapi.ExchangeWorkspaceNotFound:
		return user(engine.FailureReasonConfigurationFailed, fmt.Sprintf("Namespace workspace `%s` does not exist.", ws), said, workspaceHint)
	case errors.As(err, &exchange) && exchange.Reason == nsapi.ExchangeInvalid:
		return user(engine.FailureReasonConfigurationFailed, fmt.Sprintf("Namespace rejected the sign-in to workspace `%s`.", ws), said, workspaceHint)
	case errors.As(err, &exchange):
		return user(engine.FailureReasonConfigurationFailed, fmt.Sprintf("Namespace workspace `%s` rejected this run's ID token.", ws), said,
			fmt.Sprintf("Trust this repository by running:\n\n  nsc auth trust-relationships add --issuer %s --subject-match '%s:*:engine:namespace' --audience %s --grant '%s'",
				e.issuer, repoDID, Audience, instanceGrant.JSON()))
	case errors.As(err, &capacity) && capacity.Kind == nsapi.CapacityCPUMemory:
		return user(engine.FailureReasonResourceExhausted, fmt.Sprintf("`%s` is larger than Namespace workspace `%s` allows.", p.shape, ws),
			"Namespace said: "+capacity.Said(),
			"Pick a smaller `namespace.machine`, or raise the workspace's limits on Namespace.")
	case errors.As(err, &capacity):
		return user(engine.FailureReasonResourceExhausted, fmt.Sprintf("Namespace workspace `%s` is out of capacity.", ws), "Namespace said: "+capacity.Said())
	case errors.As(err, &usage):
		return user(engine.FailureReasonQuotaDenied, fmt.Sprintf("Namespace workspace `%s` is out of compute minutes.", ws), usage.Error())
	case errors.As(err, &platform):
		return user(engine.FailureReasonConfigurationFailed, fmt.Sprintf("Namespace workspace `%s` doesn't allow `%s` machines.", ws, platform.Requested),
			"The following machines are supported:\n"+bullets(ticked(platform.Allowed)),
			"Pick one of these in `namespace.machine`.")
	case errors.As(err, &region):
		return user(engine.FailureReasonConfigurationFailed, fmt.Sprintf("No region can run `%s` machines for Namespace workspace `%s`.", region.Platform, ws),
			"Pick a different `namespace.machine`.")
	case errors.As(err, &permission):
		return user(engine.FailureReasonConfigurationFailed, fmt.Sprintf("This run's token is missing a permission in Namespace workspace `%s`.", ws), said,
			fmt.Sprintf("The trust relationship for this repository needs a grant with every one of these actions:\n\n  %s", instanceGrant.JSON()))
	case errors.As(err, &shape) && len(shape.Sizes) > 0:
		return user(engine.FailureReasonConfigurationFailed, fmt.Sprintf("`%s` is not a machine Namespace offers.", p.shape),
			fmt.Sprintf("%s machines come in these sizes (vCPU x GB):\n%s", osName(p.shape.OS), bullets(ticked(shape.Sizes))))
	case errors.As(err, &shape):
		return user(engine.FailureReasonConfigurationFailed, fmt.Sprintf("`%s` is not a machine Namespace offers.", p.shape),
			fmt.Sprintf("The nearest is `%s`.", nearest(p.shape, shape.VCPUs, shape.MemoryGB)),
			fmt.Sprintf("%s vCPU counts:\n%s", osName(p.shape.OS), bullets(shape.VCPUs)),
			fmt.Sprintf("%s memory sizes, in GB:\n%s", osName(p.shape.OS), bullets(shape.MemoryGB)))
	case errors.As(err, &base):
		for _, sel := range p.selectors {
			if sel.Name == "macos.version" {
				return user(engine.FailureReasonConfigurationFailed, fmt.Sprintf("Namespace has no macOS image for `%s`.", sel),
					"Remove the selector to use the default image, or pick another `macos.version`.", said)
			}
		}
		return user(engine.FailureReasonConfigurationFailed, fmt.Sprintf("Namespace has no base image for `%s`.", p.shape),
			"Check `namespace.selectors`.", said)
	case errors.As(err, &pull):
		return user(engine.FailureReasonSetupFailed, fmt.Sprintf("Image `%s` couldn't be pulled.", p.image),
			"Check that the image and tag exist, and that the image is public.", said)
	}
	return engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonSetupFailed, explain(err, failed, err.Error()))
}

// a grpc deadline can come just before the context one, wait for the context
// so the caller sees a timeout and not a grpc error
func settle(ctx context.Context, err error) {
	switch status.Code(err) {
	case codes.DeadlineExceeded, codes.Canceled:
	default:
		return
	}
	if deadline, ok := ctx.Deadline(); ok && time.Until(deadline) < settleWindow {
		<-ctx.Done()
	}
}
