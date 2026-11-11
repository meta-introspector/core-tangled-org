// Package namespace runs workflows on Namespace (namespace.so) instances in
// the repo owner's own workspace. The spindle holds no Namespace credential:
// each run signs in with its own OIDC token, which Namespace accepts because
// the workspace's owner trusts this spindle's issuer for their repos.
package namespace

import (
	"context"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"maps"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"gopkg.in/yaml.v3"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/engine"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/quota"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

const (
	// the audience namespace requires of a token it exchanges
	Audience = "federation.namespaceapis.com"

	containerName = "job"
	unstableFlake = "github:nixos/nixpkgs/nixos-unstable"
	nixInstaller  = "https://install.determinate.systems/nix"

	// the instance outlives the workflow by this much, so a spindle that dies
	// before destroying it still doesn't leave it running past its deadline
	deadlineGrace = 10 * time.Minute
	// how long setup waits for the container to take commands, which includes
	// pulling the image onto a fresh machine
	readyTimeout            = 10 * time.Minute
	defaultReadyInterval    = 2 * time.Second
	defaultCapacityInterval = 15 * time.Second
	destroyTimeout          = time.Minute
	setupStepIdx            = -1
)

// where a run lives on its machine and how a step runs there. linux runs the
// workflow's image as a container, macos runs on the machine itself as the
// runner user, whose login shell carries the image's PATH
type host struct {
	container                bool
	shell                    []string
	workspace, home, profile string
	extraPath                string
}

var hosts = map[string]host{
	"linux": {
		container: true,
		shell:     []string{"bash", "-c"},
		workspace: "/tangled/workspace",
		home:      "/tangled/home",
		profile:   "/tangled/profile",
	},
	"macos": {
		// the command service starts commands outside the runner's login session,
		// where services like testmanagerd, which xcodebuild test needs, can't be
		// found. launchctl asuser moves the step into it; 501 is runner's uid on
		// namespace's macos images, and both sudos keep the step's environment
		shell: []string{
			"/usr/bin/sudo", "--preserve-env", "/bin/launchctl", "asuser", "501",
			"/usr/bin/sudo", "--preserve-env", "-H", "-u", "runner", "/bin/bash", "-lc",
		},
		workspace: "/Users/runner/tangled/workspace",
		profile:   "/Users/runner/tangled/profile",
		// where the nix the run installs puts itself
		extraPath: "/nix/var/nix/profiles/default/bin",
	},
}

type Engine struct {
	l       *slog.Logger
	cfg     config.NamespacePipelines
	issuer  string
	dev     bool
	cloud   cloud
	slotter *engine.SemaphoreSlotter
	// between tries at a container that isn't up yet
	readyInterval time.Duration
	// between tries at a workspace that's full
	capacityInterval time.Duration

	mu   sync.Mutex
	runs map[string]run
}

type run struct {
	token string
	inst  instance
}

// what InitWorkflow read off the workflow, for SetupWorkflow
type plan struct {
	workspace string
	machine   machine
	host      host
	image     string
	selectors []string
}

type Step struct {
	name        string
	kind        models.StepKind
	command     string
	environment map[string]string
}

func (s Step) Name() string                   { return s.name }
func (s Step) Command() string                { return s.command }
func (s Step) Kind() models.StepKind          { return s.kind }
func (s Step) Environment() map[string]string { return s.environment }

func New(l *slog.Logger, cfg *config.Config) *Engine {
	return &Engine{
		l:                l.With("engine", "namespace"),
		cfg:              cfg.NamespacePipelines,
		issuer:           cfg.OIDC.Issuer,
		dev:              cfg.Server.Dev,
		cloud:            newAPICloud(cfg.NamespacePipelines.IAMEndpoint, cfg.NamespacePipelines.ComputeEndpoint),
		slotter:          engine.NewSemaphoreSlotter(cfg.NamespacePipelines.MaxConcurrentWorkflows),
		readyInterval:    defaultReadyInterval,
		capacityInterval: defaultCapacityInterval,
		runs:             map[string]run{},
	}
}

func (e *Engine) MetricEngineName() string      { return "namespace" }
func (e *Engine) EngineIDTokenAudience() string { return Audience }
func (e *Engine) OwnerBilled()                  {}

func (e *Engine) QuotaResources(*models.Workflow) quota.Resources {
	return quota.Resources{quota.ResourceWorkflows: 1}
}

func (e *Engine) AcquireWorkflowSlot(ctx context.Context, wid models.WorkflowId, wf *models.Workflow, mode engine.AcquireMode) (engine.WorkflowSlot, error) {
	return e.slotter.AcquireWorkflowSlot(ctx, wid, wf, mode)
}

func (e *Engine) WorkflowTimeout() time.Duration {
	timeout, err := time.ParseDuration(e.cfg.WorkflowTimeout)
	if err != nil {
		e.l.Error("failed to parse workflow timeout", "error", err, "timeout", e.cfg.WorkflowTimeout)
		return 30 * time.Minute
	}
	return timeout
}

func (e *Engine) InitWorkflow(twf workflow.WorkflowSpec, tpl workflow.PipelineSpec) (*models.Workflow, error) {
	invalid := func(err error) error {
		return engine.ClassifiedFailure(engine.FailureClassUser, engine.FailureReasonWorkflowInvalid, err)
	}
	dwf := &struct {
		Steps []struct {
			Command     string            `yaml:"command"`
			Name        string            `yaml:"name"`
			Environment map[string]string `yaml:"environment"`
		} `yaml:"steps"`
		Image        string            `yaml:"image"`
		Dependencies []string          `yaml:"dependencies"`
		Environment  map[string]string `yaml:"environment"`
		Namespace    struct {
			Workspace string   `yaml:"workspace"`
			Machine   string   `yaml:"machine"`
			Selectors []string `yaml:"selectors"`
			Nix       bool     `yaml:"nix"`
		} `yaml:"namespace"`
	}{}
	if err := engine.DescribeManifestError(twf.Raw, dwf); err != nil {
		return nil, invalid(err)
	}
	if err := yaml.Unmarshal([]byte(twf.Raw), dwf); err != nil {
		return nil, invalid(err)
	}
	workspace := strings.TrimSpace(dwf.Namespace.Workspace)
	if workspace == "" {
		return nil, invalid(errors.New("engine: namespace needs namespace.workspace, the id of the Namespace workspace to run in (nsc workspace describe prints it as tenant_id)"))
	}
	shape := dwf.Namespace.Machine
	if shape == "" {
		shape = e.cfg.DefaultMachine
	}
	m, err := parseMachine(shape)
	if err != nil {
		return nil, invalid(fmt.Errorf("namespace.machine: %w", err))
	}
	h := hosts[m.os]
	for _, s := range dwf.Namespace.Selectors {
		if name, value, ok := strings.Cut(s, "="); !ok || name == "" || value == "" {
			return nil, invalid(fmt.Errorf("namespace.selectors: %q isn't name=value, like macos.version=26.x", s))
		}
	}
	image := strings.TrimSpace(dwf.Image)
	switch {
	case !h.container && image != "":
		return nil, invalid(fmt.Errorf("image: a %s machine runs steps on itself, so it takes no image; pick its base with namespace.selectors", m.os))
	case h.container && image == "":
		image = e.cfg.DefaultImage
	}

	md := tpl.TriggerMetadata
	if md == nil || md.Repo == nil || md.Repo.Did == "" {
		return nil, engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonRuntimeFailed,
			errors.New("missing owner DID in pipeline trigger metadata"))
	}
	wf := &models.Workflow{
		Name:        twf.Name,
		Environment: dwf.Environment,
		OwnerDID:    md.Repo.Did,
		RepoDID:     md.Repo.Did,
	}
	if md.Repo.RepoDid != nil && *md.Repo.RepoDid != "" {
		wf.RepoDID = *md.Repo.RepoDid
	}

	wf.Steps = append(wf.Steps, models.BuildCloneStep(twf, *md, e.dev))
	// a container's image brings its own nix, a bare machine gets one installed
	if !h.container && (dwf.Namespace.Nix || len(dwf.Dependencies) > 0) {
		wf.Steps = append(wf.Steps, Step{
			name:    "Install Nix",
			kind:    models.StepKindSystem,
			command: "set -o pipefail\ncurl --proto '=https' --tlsv1.2 -sSf -L " + nixInstaller + " | sh -s -- install --no-confirm",
		})
	}
	if len(dwf.Dependencies) > 0 {
		wf.Steps = append(wf.Steps, dependencyStep(dwf.Dependencies, h.profile))
	}
	for _, s := range dwf.Steps {
		wf.Steps = append(wf.Steps, Step{name: s.Name, command: s.Command, environment: s.Environment, kind: models.StepKindUser})
	}
	wf.Data = plan{
		workspace: workspace,
		machine:   m,
		host:      h,
		image:     image,
		selectors: dwf.Namespace.Selectors,
	}
	return wf, nil
}

// a bare name comes from the image's nixpkgs and anything with a # is a flake
// ref, the same as the microvm engine, whose images also define unstable. they
// go in a profile of their own: the image's profile already holds tools like
// findutils, and nix refuses a second package with the same files
func dependencyStep(deps []string, profile string) Step {
	refs := make([]string, len(deps))
	for i, dep := range deps {
		if !strings.Contains(dep, "#") {
			dep = "nixpkgs#" + dep
		}
		if rest, ok := strings.CutPrefix(dep, "unstable#"); ok {
			dep = unstableFlake + "#" + rest
		}
		refs[i] = shellQuote(dep)
	}
	return Step{
		name: "Install dependencies",
		kind: models.StepKindSystem,
		command: "nix --extra-experimental-features 'nix-command flakes' profile add --profile " + profile + " " +
			strings.Join(refs, " "),
		environment: map[string]string{"NIX_NO_COLOR": "1"},
	}
}

func shellQuote(s string) string {
	return "'" + strings.ReplaceAll(s, "'", `'\''`) + "'"
}

func (e *Engine) SetupWorkflow(ctx context.Context, wid models.WorkflowId, wf *models.Workflow, wfLogger models.WorkflowLogger) (err error) {
	p := wf.Data.(plan)
	setupStep := Step{name: "Start a Namespace instance", kind: models.StepKindSystem}
	wfLogger.ControlWriter(setupStepIdx, setupStep, models.StepStatusStart).Write([]byte{0})
	defer func() {
		wfLogger.EndWriter(setupStepIdx, setupStep, models.OutcomeOf(err)).Write([]byte{0})
	}()
	out := wfLogger.DataWriter(setupStepIdx, "stdout")

	if wf.EngineIDToken == "" {
		if !wf.TrustedSource {
			return engine.ClassifiedFailure(engine.FailureClassPolicy, engine.FailureReasonConfigurationFailed,
				errors.New("runs of code from outside the repo, like a fork's pull request, can't use the repo owner's Namespace workspace"))
		}
		return engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonConfigurationFailed,
			errors.New("this spindle couldn't sign an id token for the run, so it can't sign in to Namespace"))
	}

	lifetime := e.WorkflowTimeout() + deadlineGrace
	token, err := e.cloud.exchange(ctx, p.workspace, wf.EngineIDToken, lifetime)
	if errors.Is(err, errExchangeRejected) {
		return engine.ClassifiedFailure(engine.FailureClassUser, engine.FailureReasonConfigurationFailed, fmt.Errorf(
			"signing in to Namespace workspace %s: %w\nits owner lets this repo's runs in with:\n  nsc auth trust-relationships add --issuer %s --subject-match '%s:*' --audience %s --grant '%s'",
			p.workspace, err, e.issuer, wf.RepoDID, Audience, instanceGrant))
	}
	if err != nil {
		return engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonSetupFailed,
			fmt.Errorf("signing in to Namespace workspace %s: %w", p.workspace, err))
	}

	// fixed before any wait for room, so queueing doesn't push the backstop out
	deadline := time.Now().Add(lifetime)
	if wfDeadline, ok := ctx.Deadline(); ok {
		deadline = wfDeadline.Add(deadlineGrace)
	}
	inst, err := e.createWhenThereIsRoom(ctx, token, p, wid, deadline, out)
	if err != nil {
		return err
	}
	// registered before the wait, so a failed or canceled setup still tears it down
	e.mu.Lock()
	e.runs[wid.String()] = run{token: token, inst: inst}
	e.mu.Unlock()
	fmt.Fprintf(out, "running in Namespace workspace %s on %s/%s with %d vCPU and %d MiB, instance %s\n%s\n",
		p.workspace, p.machine.os, p.machine.arch, p.machine.vcpu, p.machine.memoryMiB, inst.id, inst.url)

	return e.awaitContainer(ctx, token, inst, p.host)
}

// a full workspace queues the run the way the spindle's own slots do, until
// the workflow's timeout runs out
func (e *Engine) createWhenThereIsRoom(ctx context.Context, token string, p plan, wid models.WorkflowId, deadline time.Time, out io.Writer) (instance, error) {
	for waited := false; ; waited = true {
		inst, err := e.cloud.create(ctx, token, instanceSpec{
			machine:   p.machine,
			container: p.host.container,
			image:     p.image,
			selectors: p.selectors,
			deadline:  deadline,
			purpose:   fmt.Sprintf("tangled spindle workflow %s", wid),
		})
		switch {
		case err == nil:
			return inst, nil
		case errors.Is(err, errMachineTooLarge):
			return inst, engine.ClassifiedFailure(engine.FailureClassUser, engine.FailureReasonConfigurationFailed,
				fmt.Errorf("namespace.machine is larger than Namespace workspace %s allows: %w", p.workspace, err))
		case !errors.Is(err, errWorkspaceFull):
			return inst, engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonSetupFailed,
				fmt.Errorf("creating an instance in Namespace workspace %s: %w", p.workspace, err))
		}
		if !waited {
			fmt.Fprintf(out, "Namespace workspace %s is running as many instances as it allows, waiting for one to end\n", p.workspace)
		}
		select {
		case <-ctx.Done():
			return inst, ctx.Err()
		case <-time.After(e.capacityInterval):
		}
	}
}

// the command service takes calls before the machine or container is up and
// fails them, so the first command is retried until it runs
func (e *Engine) awaitContainer(ctx context.Context, token string, inst instance, h host) error {
	ctx, cancel := context.WithTimeout(ctx, readyTimeout)
	defer cancel()
	dirs := shellQuote(h.workspace)
	if h.home != "" {
		dirs += " " + shellQuote(h.home)
	}
	for {
		code, err := e.cloud.run(ctx, token, inst, append(slices.Clone(h.shell), "mkdir -p "+dirs), nil, "/", io.Discard, io.Discard)
		if err == nil && code == 0 {
			return nil
		}
		if err == nil {
			err = fmt.Errorf("preparing %s exited with code %d", h.workspace, code)
		}
		select {
		case <-ctx.Done():
			return engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonSetupFailed,
				fmt.Errorf("the instance never took commands: %w", err))
		case <-time.After(e.readyInterval):
		}
	}
}

func (e *Engine) RunStep(ctx context.Context, wid models.WorkflowId, w *models.Workflow, idx int, stepSecrets []secrets.UnlockedSecret, wfLogger models.WorkflowLogger) error {
	e.mu.Lock()
	r, ok := e.runs[wid.String()]
	e.mu.Unlock()
	if !ok {
		return engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonRuntimeFailed,
			fmt.Errorf("no instance for workflow %s", wid))
	}

	step := w.Steps[idx]
	env := maps.Clone(w.Environment)
	if env == nil {
		env = map[string]string{}
	}
	if s, ok := step.(interface{ Environment() map[string]string }); ok {
		maps.Copy(env, s.Environment())
	}
	for _, s := range stepSecrets {
		env[s.Key] = s.Value
	}
	h := w.Data.(plan).host
	if h.home != "" {
		env["HOME"] = h.home
	}

	// prepended rather than set, so the image's own PATH stays behind it
	path := h.profile + "/bin"
	if h.extraPath != "" {
		path += ":" + h.extraPath
	}
	command := "export PATH=" + path + ":$PATH\n" + step.Command()
	stdout, stderr := &lossyWriter{w: wfLogger.DataWriter(idx, "stdout")}, &lossyWriter{w: wfLogger.DataWriter(idx, "stderr")}
	code, err := e.cloud.run(ctx, r.token, r.inst, append(slices.Clone(h.shell), command), env, h.workspace, stdout, stderr)
	if lost := errors.Join(stdout.err, stderr.err); lost != nil {
		e.l.Warn("step output was lost, the step ran on", "wid", wid.String(), "step", idx, "instance", r.inst.id, "err", lost)
	}
	switch {
	case errors.Is(ctx.Err(), context.DeadlineExceeded):
		return engine.ErrTimedOut
	case ctx.Err() != nil:
		return ctx.Err()
	case err != nil:
		return engine.ClassifiedFailure(engine.FailureClassInfrastructure, engine.FailureReasonRuntimeFailed,
			fmt.Errorf("running step on Namespace instance %s: %w", r.inst.id, err))
	case code != 0:
		return engine.ClassifiedFailure(engine.FailureClassUser, engine.FailureReasonCommandFailed,
			fmt.Errorf("User step error: exited with code %d", code))
	}
	return nil
}

// the spindle failing to keep a step's output, say on a full disk, says
// nothing about the step, so it runs on and the first write error is kept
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

func (e *Engine) DestroyWorkflow(ctx context.Context, wid models.WorkflowId) error {
	e.mu.Lock()
	r, ok := e.runs[wid.String()]
	delete(e.runs, wid.String())
	e.mu.Unlock()
	if !ok {
		return nil
	}
	// a canceled or timed out workflow still owns its instance
	ctx, cancel := context.WithTimeout(context.WithoutCancel(ctx), destroyTimeout)
	defer cancel()
	if err := e.cloud.destroy(ctx, r.token, r.inst.id); err != nil {
		return fmt.Errorf("destroying Namespace instance %s, its deadline still ends it: %w", r.inst.id, err)
	}
	return nil
}

// what a run's token has to be allowed in the workspace
const instanceGrant = `{"resource_type":"instance","resource_id":"*","actions":["create","get","destroy","exec"]}`

// parses nsc's machine type, os/arch:CPUxGB, e.g. linux/amd64:2x4. namespace
// decides which shapes exist; only the os decides how steps run
func parseMachine(s string) (machine, error) {
	platform, size, ok := strings.Cut(s, ":")
	osName, arch, ok2 := strings.Cut(platform, "/")
	cpu, mem, ok3 := strings.Cut(size, "x")
	if !ok || !ok2 || !ok3 || arch == "" {
		return machine{}, fmt.Errorf("%q isn't os/arch:CPUxGB, like linux/amd64:2x4", s)
	}
	if _, known := hosts[osName]; !known {
		return machine{}, fmt.Errorf("%q: steps run on linux and macos machines", s)
	}
	vcpu, err := strconv.ParseInt(cpu, 10, 32)
	if err != nil || vcpu < 1 {
		return machine{}, fmt.Errorf("%q: %q isn't a vCPU count", s, cpu)
	}
	gb, err := strconv.ParseInt(mem, 10, 32)
	if err != nil || gb < 1 || gb > 1024 {
		return machine{}, fmt.Errorf("%q: %q isn't a memory size in GB", s, mem)
	}
	return machine{os: osName, arch: arch, vcpu: int32(vcpu), memoryMiB: int32(gb * 1024)}, nil
}
