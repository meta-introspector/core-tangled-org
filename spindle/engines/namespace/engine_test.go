package namespace

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/engine"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

type ranCommand struct {
	command   []string
	env       map[string]string
	cwd       string
	container bool
}

// namespace as far as the engine can tell: a workspace that trusts one id token
type fakeCloud struct {
	mu        sync.Mutex
	trusted   string
	notReady  int
	exitCodes map[string]int32
	output    map[string][2]string
	runErr    error
	// an exchange that can't reach namespace at all
	exchangeErr error
	// the deadline every create asked for, refused ones included
	deadlines []time.Time
	// refusals the next creates get, in order
	createErrs []error
	creates    int

	exchanged []string
	created   []instanceSpec
	ran       []ranCommand
	destroyed []string
}

func (f *fakeCloud) exchange(_ context.Context, workspace, idToken string, _ time.Duration) (string, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.exchanged = append(f.exchanged, workspace)
	if f.exchangeErr != nil {
		return "", f.exchangeErr
	}
	if idToken != f.trusted {
		return "", fmt.Errorf("%w: no trust relationship matched", errExchangeRejected)
	}
	return "workspace-token", nil
}

func (f *fakeCloud) create(_ context.Context, token string, spec instanceSpec) (instance, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	if token != "workspace-token" {
		return instance{}, errors.New("access denied")
	}
	f.creates++
	f.deadlines = append(f.deadlines, spec.deadline)
	if len(f.createErrs) > 0 {
		err := f.createErrs[0]
		f.createErrs = f.createErrs[1:]
		return instance{}, err
	}
	f.created = append(f.created, spec)
	return instance{id: "inst1", url: "https://cloud.namespace.so/inst1", commandEndpoint: "https://zrh.compute.example", container: spec.container}, nil
}

func (f *fakeCloud) run(ctx context.Context, token string, inst instance, command []string, env map[string]string, cwd string, stdout, stderr io.Writer) (int32, error) {
	f.mu.Lock()
	if f.notReady > 0 {
		f.notReady--
		f.mu.Unlock()
		return 0, errors.New("container not running")
	}
	f.ran = append(f.ran, ranCommand{command: command, env: env, cwd: cwd, container: inst.container})
	// a step's command is its last line, after the engine's PATH setup
	lines := strings.Split(command[len(command)-1], "\n")
	last := lines[len(lines)-1]
	out, code, runErr := f.output[last], f.exitCodes[last], f.runErr
	f.mu.Unlock()
	if runErr != nil {
		<-ctx.Done()
		return 0, ctx.Err()
	}
	// the real client gives up on the stream when a write fails
	if _, err := io.WriteString(stdout, out[0]); err != nil {
		return 0, err
	}
	if _, err := io.WriteString(stderr, out[1]); err != nil {
		return 0, err
	}
	return code, nil
}

func (f *fakeCloud) destroy(_ context.Context, token, id string) error {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.destroyed = append(f.destroyed, id)
	return nil
}

type streams struct {
	mu  sync.Mutex
	out map[string]*bytes.Buffer
}

func (s *streams) DataWriter(idx int, stream string) io.Writer {
	s.mu.Lock()
	defer s.mu.Unlock()
	key := fmt.Sprintf("%d/%s", idx, stream)
	if s.out[key] == nil {
		s.out[key] = &bytes.Buffer{}
	}
	return s.out[key]
}
func (s *streams) ControlWriter(int, models.Step, models.StepStatus) io.Writer { return io.Discard }
func (s *streams) EndWriter(int, models.Step, models.StepOutcome) io.Writer    { return io.Discard }
func (s *streams) Close() error                                                { return nil }

func newTestEngine(t *testing.T, cloud *fakeCloud) *Engine {
	t.Helper()
	cfg := &config.Config{}
	cfg.OIDC.Issuer = "https://tokens.spindle.example"
	cfg.NamespacePipelines = config.NamespacePipelines{
		Enabled:                true,
		DefaultImage:           "registry.example/tangled/nixos:base",
		WorkflowTimeout:        "20m",
		MaxConcurrentWorkflows: 2,
		DefaultMachine:         "linux/amd64:2x4",
	}
	e := New(slog.New(slog.NewTextHandler(io.Discard, nil)), cfg)
	e.cloud = cloud
	e.readyInterval = time.Millisecond
	e.capacityInterval = time.Millisecond
	return e
}

var trigger = workflow.PipelineSpec{TriggerMetadata: &workflow.TriggerMetadata{
	Kind: string(workflow.TriggerKindPush),
	Push: &workflow.PushTriggerData{NewSha: strings.Repeat("a", 40), Ref: "refs/heads/main"},
	Repo: &workflow.TriggerRepo{Knot: "knot.example", Did: "did:plc:owner", Repo: new("repo"), RepoDid: new("did:plc:repo")},
}}

const manifest = `engine: namespace
namespace:
  workspace: tenant_abc
  machine: linux/arm64:4x8
image: ghcr.io/example/ci:1
dependencies: [go, "unstable#zig"]
environment:
  SHARED: workflow
steps:
  - name: build
    command: go build ./...
    environment:
      SHARED: step
  - name: test
    command: go test ./...
`

func initWorkflow(t *testing.T, e *Engine, raw string) *models.Workflow {
	t.Helper()
	wf, err := e.InitWorkflow(workflow.WorkflowSpec{Name: "ci", Raw: raw}, trigger)
	if err != nil {
		t.Fatalf("InitWorkflow: %v", err)
	}
	wf.TrustedSource = true
	wf.EngineIDToken = "run-token"
	return wf
}

func userSteps(wf *models.Workflow) (idx []int) {
	for i, s := range wf.Steps {
		if s.Kind() == models.StepKindUser {
			idx = append(idx, i)
		}
	}
	return idx
}

func TestARunSignsInCreatesItsInstanceAndRunsEachStepThere(t *testing.T) {
	cloud := &fakeCloud{
		trusted:  "run-token",
		notReady: 2,
		output:   map[string][2]string{"go build ./...": {"built\n", "warning\n"}},
	}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, manifest)
	wid := models.WorkflowId{PipelineId: "p1", Name: "ci"}
	logs := &streams{out: map[string]*bytes.Buffer{}}

	before := time.Now()
	if err := e.SetupWorkflow(context.Background(), wid, wf, logs); err != nil {
		t.Fatalf("SetupWorkflow: %v", err)
	}
	if len(cloud.exchanged) != 1 || cloud.exchanged[0] != "tenant_abc" {
		t.Fatalf("exchanged into %v, want the workflow's workspace once", cloud.exchanged)
	}
	spec := cloud.created[0]
	if spec.machine != (machine{os: "linux", arch: "arm64", vcpu: 4, memoryMiB: 8192}) {
		t.Errorf("machine = %+v, want the workflow's linux/arm64:4x8", spec.machine)
	}
	if spec.image != "ghcr.io/example/ci:1" {
		t.Errorf("image = %q, want the workflow's own", spec.image)
	}
	// the deadline is the backstop when the spindle dies, so it must outlast the run
	if min := before.Add(20 * time.Minute); spec.deadline.Before(min) {
		t.Errorf("deadline %v ends before the workflow's 20m timeout", spec.deadline)
	}

	user := userSteps(wf)
	for _, idx := range user {
		if err := e.RunStep(context.Background(), wid, wf, idx, []secrets.UnlockedSecret{{Key: "API_KEY", Value: "s3cret"}}, logs); err != nil {
			t.Fatalf("RunStep %d: %v", idx, err)
		}
	}
	build := cloud.ran[len(cloud.ran)-2]
	linux := hosts["linux"]
	want := "export PATH=" + linux.profile + "/bin:$PATH\ngo build ./..."
	if got := build.command; len(got) != 3 || got[0] != "bash" || got[2] != want || !build.container {
		t.Errorf("ran %q (in container: %v), want the step's command through bash in the container with the dependencies first on PATH", got, build.container)
	}
	if build.cwd != linux.workspace {
		t.Errorf("cwd = %q, want the checkout at %s", build.cwd, linux.workspace)
	}
	for key, want := range map[string]string{"SHARED": "step", "API_KEY": "s3cret", "HOME": linux.home} {
		if build.env[key] != want {
			t.Errorf("step env %s = %q, want %q", key, build.env[key], want)
		}
	}
	if test := cloud.ran[len(cloud.ran)-1]; test.env["SHARED"] != "workflow" {
		t.Errorf("a step without its own SHARED got %q, want the workflow's", test.env["SHARED"])
	}
	if got := logs.out[fmt.Sprintf("%d/stdout", user[0])].String(); got != "built\n" {
		t.Errorf("stdout = %q", got)
	}
	if got := logs.out[fmt.Sprintf("%d/stderr", user[0])].String(); got != "warning\n" {
		t.Errorf("stderr = %q", got)
	}

	for range 2 {
		if err := e.DestroyWorkflow(context.Background(), wid); err != nil {
			t.Fatalf("DestroyWorkflow: %v", err)
		}
	}
	if len(cloud.destroyed) != 1 || cloud.destroyed[0] != "inst1" {
		t.Fatalf("destroyed %v, want the instance once however often teardown runs", cloud.destroyed)
	}
}

func TestStepsRunAfterTheCheckoutTheyBuild(t *testing.T) {
	e := newTestEngine(t, &fakeCloud{})
	wf := initWorkflow(t, e, manifest)
	clone := -1
	for i, s := range wf.Steps {
		if strings.HasPrefix(s.Name(), "Clone repository") {
			clone = i
		}
	}
	if user := userSteps(wf); clone < 0 || user[0] < clone {
		t.Fatalf("steps %v: the clone has to come before the user's steps", wf.Steps)
	}
}

func TestAFailingStepFailsAsTheUsersError(t *testing.T) {
	cloud := &fakeCloud{trusted: "run-token", exitCodes: map[string]int32{"go test ./...": 2}}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, manifest)
	wid := models.WorkflowId{PipelineId: "p1", Name: "ci"}
	logs := &streams{out: map[string]*bytes.Buffer{}}
	if err := e.SetupWorkflow(context.Background(), wid, wf, logs); err != nil {
		t.Fatal(err)
	}
	err := e.RunStep(context.Background(), wid, wf, userSteps(wf)[1], nil, logs)
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != engine.FailureClassUser || failure.Reason != engine.FailureReasonCommandFailed {
		t.Fatalf("err = %v, want the user's command failure", err)
	}
	if !strings.Contains(err.Error(), "exited with code 2") {
		t.Fatalf("err = %v, want the exit code", err)
	}
}

func TestAStepPastTheDeadlineTimesOut(t *testing.T) {
	cloud := &fakeCloud{trusted: "run-token"}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, manifest)
	wid := models.WorkflowId{PipelineId: "p1", Name: "ci"}
	logs := &streams{out: map[string]*bytes.Buffer{}}
	if err := e.SetupWorkflow(context.Background(), wid, wf, logs); err != nil {
		t.Fatal(err)
	}
	cloud.runErr = errors.New("hangs")
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Millisecond)
	defer cancel()
	if err := e.RunStep(ctx, wid, wf, userSteps(wf)[0], nil, logs); !errors.Is(err, engine.ErrTimedOut) {
		t.Fatalf("err = %v, want engine.ErrTimedOut", err)
	}
}

func TestAForkRunNeverReachesTheWorkspace(t *testing.T) {
	cloud := &fakeCloud{trusted: "run-token"}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, manifest)
	wf.TrustedSource, wf.EngineIDToken = false, ""
	err := e.SetupWorkflow(context.Background(), models.WorkflowId{PipelineId: "p1", Name: "ci"}, wf, &streams{out: map[string]*bytes.Buffer{}})
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != engine.FailureClassPolicy {
		t.Fatalf("err = %v, want a policy failure", err)
	}
	if len(cloud.exchanged)+len(cloud.created) != 0 {
		t.Fatalf("a fork run reached namespace: exchanged %v, created %v", cloud.exchanged, cloud.created)
	}
}

func TestAnUntrustingWorkspaceSaysHowToTrustTheRepo(t *testing.T) {
	cloud := &fakeCloud{trusted: "someone-elses-token"}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, manifest)
	err := e.SetupWorkflow(context.Background(), models.WorkflowId{PipelineId: "p1", Name: "ci"}, wf, &streams{out: map[string]*bytes.Buffer{}})
	if err == nil {
		t.Fatal("setup signed in to a workspace that doesn't trust the run")
	}
	for _, want := range []string{"tenant_abc", "--issuer https://tokens.spindle.example", "--subject-match 'did:plc:repo:*'", "--audience " + Audience} {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("err %q doesn't say %q", err, want)
		}
	}
	if len(cloud.created) != 0 {
		t.Fatalf("created %v without a workspace token", cloud.created)
	}
}

func TestWorkflowManifestErrors(t *testing.T) {
	e := newTestEngine(t, &fakeCloud{})
	for name, raw := range map[string]string{
		"no workspace":    "engine: namespace\nsteps: [{name: a, command: true}]\n",
		"bad machine":     "engine: namespace\nnamespace: {workspace: t, machine: big}\n",
		"windows machine": "engine: namespace\nnamespace: {workspace: t, machine: windows/amd64:4x8}\n",
		"macos image":     "engine: namespace\nnamespace: {workspace: t, machine: macos/arm64:6x14}\nimage: alpine\n",
		"bad selector":    "engine: namespace\nnamespace: {workspace: t, machine: macos/arm64:6x14, selectors: [macos.version]}\n",
		"zero memory":     "engine: namespace\nnamespace: {workspace: t, machine: linux/amd64:2x0}\n",
	} {
		_, err := e.InitWorkflow(workflow.WorkflowSpec{Name: "ci", Raw: raw}, trigger)
		var failure *engine.WorkflowFailure
		if !errors.As(err, &failure) || failure.Reason != engine.FailureReasonWorkflowInvalid {
			t.Errorf("%s: err = %v, want an invalid workflow", name, err)
		}
	}
}

func TestDefaultMachineAppliesWhenTheWorkflowNamesNone(t *testing.T) {
	cloud := &fakeCloud{trusted: "run-token"}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, "engine: namespace\nnamespace: {workspace: tenant_abc}\nsteps: [{name: a, command: 'true'}]\n")
	if err := e.SetupWorkflow(context.Background(), models.WorkflowId{PipelineId: "p1", Name: "ci"}, wf, &streams{out: map[string]*bytes.Buffer{}}); err != nil {
		t.Fatal(err)
	}
	if got := cloud.created[0]; got.machine != (machine{os: "linux", arch: "amd64", vcpu: 2, memoryMiB: 4096}) || got.image != "registry.example/tangled/nixos:base" {
		t.Fatalf("created %+v, want the spindle's default machine and image", got)
	}
}

func TestDependenciesInstallFromNixpkgsOrAFlakeBeforeTheUsersSteps(t *testing.T) {
	e := newTestEngine(t, &fakeCloud{})
	wf := initWorkflow(t, e, manifest)
	install := -1
	for i, s := range wf.Steps {
		if s.Name() == "Install dependencies" {
			install = i
		}
	}
	if user := userSteps(wf); install < 0 || install > user[0] {
		t.Fatalf("steps %v: dependencies have to be installed before the user's steps", wf.Steps)
	}
	cmd := wf.Steps[install].Command()
	for _, want := range []string{"--profile " + hosts["linux"].profile, "'nixpkgs#go'", "'github:nixos/nixpkgs/nixos-unstable#zig'"} {
		if !strings.Contains(cmd, want) {
			t.Errorf("install command %q lacks %s", cmd, want)
		}
	}
}

func TestADependencyCantBreakOutOfTheInstallCommand(t *testing.T) {
	e := newTestEngine(t, &fakeCloud{})
	wf := initWorkflow(t, e, "engine: namespace\nnamespace: {workspace: t}\ndependencies: [\"x'; touch /pwned; '\"]\n")
	want := `'nixpkgs#x'\''; touch /pwned; '\'''`
	for _, s := range wf.Steps {
		if s.Name() == "Install dependencies" && !strings.HasSuffix(s.Command(), want) {
			t.Fatalf("install command %q, want the dependency quoted as %s", s.Command(), want)
		}
	}
}

func TestNoDependenciesNoInstallStep(t *testing.T) {
	e := newTestEngine(t, &fakeCloud{})
	wf := initWorkflow(t, e, "engine: namespace\nnamespace: {workspace: t}\nsteps: [{name: a, command: 'true'}]\n")
	for _, s := range wf.Steps {
		if s.Name() == "Install dependencies" {
			t.Fatal("a workflow without dependencies got an install step")
		}
	}
}

func full() error {
	return classifyCreateError(status.Error(codes.ResourceExhausted, "1st instance limit (want 16 vCPU 32 GB RAM; used all of 32 vCPU 64 GB RAM)"))
}

func TestAFullWorkspaceQueuesTheRunUntilAnInstanceFits(t *testing.T) {
	cloud := &fakeCloud{trusted: "run-token", createErrs: []error{full(), full()}}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, manifest)
	logs := &streams{out: map[string]*bytes.Buffer{}}
	if err := e.SetupWorkflow(context.Background(), models.WorkflowId{PipelineId: "p1", Name: "ci"}, wf, logs); err != nil {
		t.Fatalf("SetupWorkflow: %v", err)
	}
	if cloud.creates != 3 || len(cloud.created) != 1 {
		t.Fatalf("creates = %d, created = %d, want two refusals then one instance", cloud.creates, len(cloud.created))
	}
	if got := logs.out["-1/stdout"].String(); strings.Count(got, "waiting for one to end") != 1 {
		t.Errorf("setup log %q, want the wait said once", got)
	}
}

func TestAQueuedRunGivesUpWhenItsTimeRunsOut(t *testing.T) {
	refusals := make([]error, 10_000)
	for i := range refusals {
		refusals[i] = full()
	}
	cloud := &fakeCloud{trusted: "run-token", createErrs: refusals}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, manifest)
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Millisecond)
	defer cancel()
	err := e.SetupWorkflow(ctx, models.WorkflowId{PipelineId: "p1", Name: "ci"}, wf, &streams{out: map[string]*bytes.Buffer{}})
	if !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("err = %v, want the workflow's deadline", err)
	}
}

func TestAMachineTheWorkspaceNeverAllowsFailsAtOnceAsTheWorkflowsError(t *testing.T) {
	tooLarge := classifyCreateError(status.Error(codes.ResourceExhausted, "failed to create instance: requesting more machine resources than workspace quota allows (requesting 16x32, maximum 8x16)"))
	cloud := &fakeCloud{trusted: "run-token", createErrs: []error{tooLarge}}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, manifest)
	err := e.SetupWorkflow(context.Background(), models.WorkflowId{PipelineId: "p1", Name: "ci"}, wf, &streams{out: map[string]*bytes.Buffer{}})
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != engine.FailureClassUser {
		t.Fatalf("err = %v, want the workflow's own error", err)
	}
	if !strings.Contains(err.Error(), "maximum 8x16") || cloud.creates != 1 {
		t.Fatalf("err = %v after %d creates, want Namespace's maximum after one try", err, cloud.creates)
	}
}

func TestOtherCreateFailuresAreNotRetried(t *testing.T) {
	cloud := &fakeCloud{trusted: "run-token", createErrs: []error{classifyCreateError(status.Error(codes.InvalidArgument, "bad image"))}}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, manifest)
	err := e.SetupWorkflow(context.Background(), models.WorkflowId{PipelineId: "p1", Name: "ci"}, wf, &streams{out: map[string]*bytes.Buffer{}})
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != engine.FailureClassInfrastructure || cloud.creates != 1 {
		t.Fatalf("err = %v after %d creates, want one infrastructure failure", err, cloud.creates)
	}
}

const macosManifest = `engine: namespace
namespace:
  workspace: tenant_abc
  machine: macos/arm64:6x14
  selectors: [macos.version=26.x, image.with=xcode-26]
dependencies: [zig]
steps:
  - name: build
    command: xcodebuild -version
`

func TestAMacRunsOnTheMachineItselfWithNixInstalledFirst(t *testing.T) {
	cloud := &fakeCloud{trusted: "run-token"}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, macosManifest)
	wid := models.WorkflowId{PipelineId: "p1", Name: "ci"}
	logs := &streams{out: map[string]*bytes.Buffer{}}
	if err := e.SetupWorkflow(context.Background(), wid, wf, logs); err != nil {
		t.Fatalf("SetupWorkflow: %v", err)
	}
	spec := cloud.created[0]
	if spec.container || spec.image != "" || !slices.Equal(spec.selectors, []string{"macos.version=26.x", "image.with=xcode-26"}) {
		t.Fatalf("created %+v, want the bare machine with the workflow's selectors", spec)
	}

	var names []string
	for _, s := range wf.Steps {
		names = append(names, s.Name())
	}
	install, deps := slices.Index(names, "Install Nix"), slices.Index(names, "Install dependencies")
	if install < 0 || deps < install || deps > userSteps(wf)[0] {
		t.Fatalf("steps %q: nix has to be installed before the dependencies, and both before the user's steps", names)
	}
	if cmd := wf.Steps[deps].Command(); !strings.Contains(cmd, "--profile "+hosts["macos"].profile) {
		t.Errorf("dependencies go to %q, want the mac profile", cmd)
	}

	if err := e.RunStep(context.Background(), wid, wf, userSteps(wf)[0], nil, logs); err != nil {
		t.Fatalf("RunStep: %v", err)
	}
	ran := cloud.ran[len(cloud.ran)-1]
	mac := hosts["macos"]
	if n := len(ran.command); ran.container || n < 3 || ran.command[n-3] != "/bin/bash" || ran.command[n-2] != "-lc" ||
		!slices.Contains(ran.command, "asuser") || ran.cwd != mac.workspace {
		t.Errorf("ran %+v, want a login shell in the runner's session on the machine, in %s", ran, mac.workspace)
	}
	if _, set := ran.env["HOME"]; set {
		t.Errorf("HOME = %q, but a mac run keeps the runner's own home", ran.env["HOME"])
	}
	if script := ran.command[len(ran.command)-1]; !strings.Contains(script, mac.profile+"/bin:"+mac.extraPath+":$PATH") {
		t.Errorf("command %q, want the run's profile and the installed nix first on PATH", script)
	}
}

func TestAMacWithoutDependenciesOrNixInstallsNothing(t *testing.T) {
	e := newTestEngine(t, &fakeCloud{})
	wf := initWorkflow(t, e, "engine: namespace\nnamespace: {workspace: t, machine: macos/arm64:6x14}\nsteps: [{name: a, command: 'true'}]\n")
	for _, s := range wf.Steps {
		if strings.HasPrefix(s.Name(), "Install") {
			t.Fatalf("got %q, want nothing installed", s.Name())
		}
	}
	withNix := initWorkflow(t, e, "engine: namespace\nnamespace: {workspace: t, machine: macos/arm64:6x14, nix: true}\nsteps: [{name: a, command: 'true'}]\n")
	if !slices.ContainsFunc(withNix.Steps, func(s models.Step) bool { return s.Name() == "Install Nix" }) {
		t.Fatal("namespace.nix: true installed no nix")
	}
}

// a log on a disk that's full
type fullDisk struct{ streams }

func (*fullDisk) DataWriter(int, string) io.Writer { return failingWriter{} }

type failingWriter struct{}

func (failingWriter) Write([]byte) (int, error) { return 0, errors.New("no space left on device") }

func TestASpindleThatCantKeepTheLogDoesntFailTheStep(t *testing.T) {
	cloud := &fakeCloud{
		trusted:   "run-token",
		output:    map[string][2]string{"go build ./...": {"built\n", "warning\n"}, "go test ./...": {"FAIL\n", ""}},
		exitCodes: map[string]int32{"go test ./...": 3},
	}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, manifest)
	wid := models.WorkflowId{PipelineId: "p1", Name: "ci"}
	logs := &fullDisk{streams{out: map[string]*bytes.Buffer{}}}
	if err := e.SetupWorkflow(context.Background(), wid, wf, logs); err != nil {
		t.Fatalf("SetupWorkflow: %v", err)
	}
	user := userSteps(wf)
	if err := e.RunStep(context.Background(), wid, wf, user[0], nil, logs); err != nil {
		t.Fatalf("a step that exited 0 failed because its log couldn't be written: %v", err)
	}
	// the step's own result still decides
	err := e.RunStep(context.Background(), wid, wf, user[1], nil, logs)
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != engine.FailureClassUser || !strings.Contains(err.Error(), "exited with code 3") {
		t.Fatalf("err = %v, want the step's own exit code 3", err)
	}
}

func TestANamespaceOutageIsntTheReposTrustSetup(t *testing.T) {
	cloud := &fakeCloud{trusted: "run-token", exchangeErr: status.Error(codes.Unavailable, "connection refused")}
	e := newTestEngine(t, cloud)
	wf := initWorkflow(t, e, manifest)
	err := e.SetupWorkflow(context.Background(), models.WorkflowId{PipelineId: "p1", Name: "ci"}, wf, &streams{out: map[string]*bytes.Buffer{}})
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != engine.FailureClassInfrastructure {
		t.Fatalf("err = %v, want an infrastructure failure", err)
	}
	if strings.Contains(err.Error(), "trust-relationships") {
		t.Fatalf("err = %v tells the owner to fix a trust relationship an outage has nothing to do with", err)
	}
}

func TestWaitingForRoomDoesntPushTheInstanceDeadlineOut(t *testing.T) {
	cloud := &fakeCloud{trusted: "run-token", createErrs: []error{full(), full()}}
	e := newTestEngine(t, cloud)
	e.capacityInterval = 20 * time.Millisecond
	wf := initWorkflow(t, e, manifest)
	ctx, cancel := context.WithTimeout(context.Background(), time.Hour)
	defer cancel()
	wfDeadline, _ := ctx.Deadline()
	if err := e.SetupWorkflow(ctx, models.WorkflowId{PipelineId: "p1", Name: "ci"}, wf, &streams{out: map[string]*bytes.Buffer{}}); err != nil {
		t.Fatalf("SetupWorkflow: %v", err)
	}
	if len(cloud.deadlines) != 3 {
		t.Fatalf("%d creates, want 3", len(cloud.deadlines))
	}
	for i, d := range cloud.deadlines {
		if !d.Equal(wfDeadline.Add(deadlineGrace)) {
			t.Fatalf("create %d asked for %v, want the workflow's deadline plus grace, %v", i, d, wfDeadline.Add(deadlineGrace))
		}
	}
}
