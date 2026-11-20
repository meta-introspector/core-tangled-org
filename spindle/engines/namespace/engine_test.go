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

	computepb "buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/cloud/compute/v1beta"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
	"google.golang.org/protobuf/protoadapt"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/engine"
	"tangled.org/core/spindle/engines/namespace/nsapi"
	"tangled.org/core/spindle/engines/namespace/nsapi/nsapitest"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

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

func newLogs() *streams { return &streams{out: map[string]*bytes.Buffer{}} }

func newTestEngine(t *testing.T, script func(*nsapitest.Fake)) (*Engine, *nsapitest.Fake) {
	t.Helper()
	cfg := &config.Config{}
	cfg.OIDC.Issuer = "https://tokens.spindle.example"
	cfg.NamespacePipelines = config.NamespacePipelines{
		Enabled:         true,
		DefaultImage:    "registry.example/tangled/nixos:base",
		WorkflowTimeout: 20 * time.Minute,
		DefaultMachine:  "linux/amd64:2x4",
		IAMEndpoint:     nsapitest.IAMEndpoint,
		ComputeEndpoint: nsapitest.ComputeEndpoint,
	}
	e, err := New(slog.New(slog.NewTextHandler(io.Discard, nil)), cfg)
	if err != nil {
		t.Fatal(err)
	}
	ns, client := nsapitest.Start(t)
	ns.Set(func(f *nsapitest.Fake) {
		f.TrustedIDToken = "run-token"
		if script != nil {
			script(f)
		}
	})
	e.api = client
	e.capacityBackoff = backoff{first: time.Millisecond, max: time.Millisecond}
	return e, ns
}

func steps(output map[string][2]string, exitCodes map[string]int32) nsapitest.RunFunc {
	return func(_ context.Context, req *computepb.RunCommandRequest, send func(nsapitest.Output) error) (*int32, error) {
		args := req.GetCommand().GetCommand()
		lines := strings.Split(args[len(args)-1], "\n")
		last := lines[len(lines)-1]
		out := output[last]
		if out[0] != "" {
			send(nsapitest.Output{Stream: computepb.RunCommandResponse_STDOUT, Data: out[0]})
		}
		if out[1] != "" {
			send(nsapitest.Output{Stream: computepb.RunCommandResponse_STDERR, Data: out[1]})
		}
		return nsapitest.Exit(exitCodes[last]), nil
	}
}

func hang(ctx context.Context, _ *computepb.RunCommandRequest, _ func(nsapitest.Output) error) (*int32, error) {
	<-ctx.Done()
	return nil, ctx.Err()
}

func envOf(req *computepb.RunCommandRequest) map[string]string {
	env := map[string]string{}
	for _, v := range req.GetCommand().GetEnvVars() {
		env[v.GetName()] = v.GetValue()
	}
	return env
}

func refusal(code codes.Code, msg string, details ...protoadapt.MessageV1) error {
	st, err := status.New(code, msg).WithDetails(details...)
	if err != nil {
		panic(err)
	}
	return st.Err()
}

func cpuMemory(requested, used, limit [2]int32, description string) error {
	r := func(v [2]int32) *computepb.ResourceLimitsError_Resource {
		return &computepb.ResourceLimitsError_Resource{VirtualCpu: v[0], MemoryMegabytes: v[1]}
	}
	return refusal(codes.ResourceExhausted, description, &computepb.ResourceLimitsError{
		Kind: computepb.ResourceLimitsError_CPU_MEMORY_LIMIT, Requested: r(requested), Used: r(used), Limits: r(limit), Description: description,
	})
}

func full() error {
	return cpuMemory([2]int32{16, 32768}, [2]int32{32, 65536}, [2]int32{32, 65536}, "1st instance limit (want 16 vCPU 32 GB RAM; used all of 32 vCPU 64 GB RAM)")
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
	wf.RepoDID = "did:plc:repo"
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

var wid = models.WorkflowId{PipelineId: "p1", Name: "ci"}

func TestARunSignsInCreatesItsInstanceAndRunsEachStepThere(t *testing.T) {
	e, ns := newTestEngine(t, func(f *nsapitest.Fake) {
		f.Run = steps(map[string][2]string{"go build ./...": {"built\n", "warning\n"}}, nil)
	})
	wf := initWorkflow(t, e, manifest)
	logs := newLogs()

	before := time.Now()
	if err := setup(context.Background(), e, wf, logs); err != nil {
		t.Fatalf("SetupWorkflow: %v", err)
	}
	if ex := ns.Exchanges(); len(ex) != 1 || ex[0].GetTenantId() != "tenant_abc" {
		t.Fatalf("exchanged into %v, want the workflow's workspace once", ex)
	}
	req := ns.Creates()[0]
	if s := req.GetShape(); s.GetOs() != "linux" || s.GetMachineArch() != "arm64" || s.GetVirtualCpu() != 4 || s.GetMemoryMegabytes() != 8192 {
		t.Errorf("shape = %v, want the workflow's linux/arm64:4x8", s)
	}
	if ct := req.GetContainers(); len(ct) != 1 || ct[0].GetImageRef() != "ghcr.io/example/ci:1" {
		t.Errorf("containers = %v, want the workflow's own image", ct)
	}
	if min := before.Add(20 * time.Minute); req.GetDeadline().AsTime().Before(min) {
		t.Errorf("deadline %v ends before the workflow's 20m timeout", req.GetDeadline().AsTime())
	}

	user := userSteps(wf)
	for _, idx := range user {
		if err := e.RunStep(context.Background(), wid, wf, idx, []secrets.UnlockedSecret{{Key: "API_KEY", Value: "s3cret"}}, logs); err != nil {
			t.Fatalf("RunStep %d: %v", idx, err)
		}
	}
	runs := ns.Runs()
	build := runs[len(runs)-2]
	linux := hosts[nsapi.Linux]
	want := append(linux.asUser(), "bash", "-c", "export PATH="+linux.profile+"/bin:"+linux.extraPath+":$PATH\ngo build ./...")
	if got := build.GetCommand().GetCommand(); !slices.Equal(got, want) || build.GetTargetContainerName() != "job" {
		t.Errorf("ran %q (in container %q), want the step's command through bash as uid %s in the job container with the dependencies first on PATH", got, build.GetTargetContainerName(), linux.uid)
	}
	if build.GetCommand().GetCwd() != linux.workspace {
		t.Errorf("cwd = %q, want the checkout at %s", build.GetCommand().GetCwd(), linux.workspace)
	}
	env := envOf(build)
	for key, want := range map[string]string{"SHARED": "step", "API_KEY": "s3cret", "HOME": linux.home} {
		if env[key] != want {
			t.Errorf("step env %s = %q, want %q", key, env[key], want)
		}
	}
	if test := envOf(runs[len(runs)-1]); test["SHARED"] != "workflow" {
		t.Errorf("a step without its own SHARED got %q, want the workflow's", test["SHARED"])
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
	if got := ns.Destroys(); !slices.Equal(got, []string{nsapitest.InstanceID}) {
		t.Fatalf("destroyed %v, want the instance once however often teardown runs", got)
	}
}

func TestStepsRunAfterTheCheckoutTheyBuild(t *testing.T) {
	e, _ := newTestEngine(t, nil)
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
	e, _ := newTestEngine(t, func(f *nsapitest.Fake) { f.Run = steps(nil, map[string]int32{"go test ./...": 2}) })
	wf := initWorkflow(t, e, manifest)
	logs := newLogs()
	if err := setup(context.Background(), e, wf, logs); err != nil {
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
	e, ns := newTestEngine(t, nil)
	wf := initWorkflow(t, e, manifest)
	logs := newLogs()
	if err := setup(context.Background(), e, wf, logs); err != nil {
		t.Fatal(err)
	}
	ns.Set(func(f *nsapitest.Fake) { f.Run = hang })
	ctx, cancel := context.WithTimeout(context.Background(), 50*time.Millisecond)
	defer cancel()
	if err := e.RunStep(ctx, wid, wf, userSteps(wf)[0], nil, logs); !errors.Is(err, engine.ErrTimedOut) {
		t.Fatalf("err = %v, want engine.ErrTimedOut", err)
	}
}

func TestAForkRunNeverReachesTheWorkspace(t *testing.T) {
	e, ns := newTestEngine(t, nil)
	wf := initWorkflow(t, e, manifest)
	wf.TrustedSource, wf.EngineIDToken = false, ""
	err := setup(context.Background(), e, wf, newLogs())
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != engine.FailureClassPolicy {
		t.Fatalf("err = %v, want a policy failure", err)
	}
	if len(ns.Exchanges())+len(ns.Creates()) != 0 {
		t.Fatalf("a fork run reached namespace: exchanged %v, created %v", ns.Exchanges(), ns.Creates())
	}
}

func TestAnUntrustingWorkspaceSaysHowToTrustTheRepo(t *testing.T) {
	e, ns := newTestEngine(t, func(f *nsapitest.Fake) { f.TrustedIDToken = "someone-elses-token" })
	wf := initWorkflow(t, e, manifest)
	err := setup(context.Background(), e, wf, newLogs())
	if err == nil {
		t.Fatal("setup signed in to a workspace that doesn't trust the run")
	}
	for _, want := range []string{"tenant_abc", "--issuer https://tokens.spindle.example", "--subject-match 'did:plc:repo:*:engine:namespace'", "--audience " + Audience} {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("err %q doesn't say %q", err, want)
		}
	}
	if len(ns.Creates()) != 0 {
		t.Fatalf("created %v without a workspace token", ns.Creates())
	}
}

func TestAMissingWorkspaceSaysToCheckTheWorkspaceNotTheTrust(t *testing.T) {
	e, _ := newTestEngine(t, func(f *nsapitest.Fake) { f.ExchangeErr = status.Error(codes.NotFound, "no such tenant") })
	wf := initWorkflow(t, e, manifest)
	err := setup(context.Background(), e, wf, newLogs())
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != engine.FailureClassUser {
		t.Fatalf("err = %v, want the workflow's own error", err)
	}
	if !strings.Contains(err.Error(), "namespace.workspace") || strings.Contains(err.Error(), "trust-relationships") {
		t.Fatalf("err = %v, want it to point at namespace.workspace and not the trust relationship", err)
	}
}

func TestWorkflowManifestErrors(t *testing.T) {
	e, _ := newTestEngine(t, nil)
	for name, raw := range map[string]string{
		"no workspace":    "engine: namespace\nsteps: [{name: a, command: true}]\n",
		"bad machine":     "engine: namespace\nnamespace: {workspace: t, machine: big}\n",
		"windows machine": "engine: namespace\nnamespace: {workspace: t, machine: windows/amd64:4x8}\n",
		"macos image":     "engine: namespace\nnamespace: {workspace: t, machine: macos/arm64:6x14}\nimage: alpine\n",
		"bad selector":    "engine: namespace\nnamespace: {workspace: t, machine: macos/arm64:6x14, selectors: [macos.version]}\n",
		"zero memory":     "engine: namespace\nnamespace: {workspace: t, machine: linux/amd64:2x0}\n",
		"kvm on arm64":    "engine: namespace\nnamespace: {workspace: t, machine: linux/arm64:4x8, kvm: true}\n",
		"kvm on macos":    "engine: namespace\nnamespace: {workspace: t, machine: macos/arm64:6x14, kvm: true}\n",
	} {
		_, err := e.InitWorkflow(workflow.WorkflowSpec{Name: "ci", Raw: raw}, trigger)
		var failure *engine.WorkflowFailure
		if !errors.As(err, &failure) || failure.Reason != engine.FailureReasonWorkflowInvalid {
			t.Errorf("%s: err = %v, want an invalid workflow", name, err)
		}
	}
}

func TestDefaultMachineAppliesWhenTheWorkflowNamesNone(t *testing.T) {
	e, ns := newTestEngine(t, nil)
	wf := initWorkflow(t, e, "engine: namespace\nnamespace: {workspace: tenant_abc}\nsteps: [{name: a, command: 'true'}]\n")
	if err := setup(context.Background(), e, wf, newLogs()); err != nil {
		t.Fatal(err)
	}
	req := ns.Creates()[0]
	s, ct := req.GetShape(), req.GetContainers()
	if s.GetOs() != "linux" || s.GetMachineArch() != "amd64" || s.GetVirtualCpu() != 2 || s.GetMemoryMegabytes() != 4096 ||
		len(ct) != 1 || ct[0].GetImageRef() != "registry.example/tangled/nixos:base" {
		t.Fatalf("created %v, want the spindle's default machine and image", req)
	}
}

func TestKVMGoesToTheContainerOnlyWhereTheMachineHasIt(t *testing.T) {
	for name, tt := range map[string]struct {
		namespace string
		want      bool
	}{
		"amd64":           {"{workspace: t, machine: linux/amd64:2x4}", true},
		"amd64 opted out": {"{workspace: t, machine: linux/amd64:2x4, kvm: false}", false},
		"arm64":           {"{workspace: t, machine: linux/arm64:4x8}", false},
		"arm64 no kvm":    {"{workspace: t, machine: linux/arm64:4x8, kvm: false}", false},
		"macos":           {"{workspace: t, machine: macos/arm64:6x14}", false},
	} {
		e, ns := newTestEngine(t, nil)
		wf := initWorkflow(t, e, "engine: namespace\nnamespace: "+tt.namespace+"\nsteps: [{name: a, command: 'true'}]\n")
		if err := setup(context.Background(), e, wf, newLogs()); err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		ct := ns.Creates()[0].GetContainers()
		if got := len(ct) == 1 && slices.Contains(ct[0].GetExperimental().GetDevices(), "/dev/kvm"); got != tt.want {
			t.Errorf("%s: kvm = %v, want %v", name, got, tt.want)
		}
	}
}

func TestDependenciesInstallFromNixpkgsOrAFlakeBeforeTheUsersSteps(t *testing.T) {
	e, _ := newTestEngine(t, nil)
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
	for _, want := range []string{"--profile " + hosts[nsapi.Linux].profile, "'nixpkgs#go'", "'github:nixos/nixpkgs/nixos-unstable#zig'"} {
		if !strings.Contains(cmd, want) {
			t.Errorf("install command %q lacks %s", cmd, want)
		}
	}
}

func TestADependencyCantBreakOutOfTheInstallCommand(t *testing.T) {
	e, _ := newTestEngine(t, nil)
	wf := initWorkflow(t, e, "engine: namespace\nnamespace: {workspace: t}\ndependencies: [\"x'; touch /pwned; '\"]\n")
	want := `'nixpkgs#x'\''; touch /pwned; '\'''`
	for _, s := range wf.Steps {
		if s.Name() == "Install dependencies" && !strings.HasSuffix(s.Command(), want) {
			t.Fatalf("install command %q, want the dependency quoted as %s", s.Command(), want)
		}
	}
}

func TestNoDependenciesNoInstallStep(t *testing.T) {
	e, _ := newTestEngine(t, nil)
	wf := initWorkflow(t, e, "engine: namespace\nnamespace: {workspace: t}\nsteps: [{name: a, command: 'true'}]\n")
	for _, s := range wf.Steps {
		if s.Name() == "Install dependencies" {
			t.Fatal("a workflow without dependencies got an install step")
		}
	}
}

func TestAFullWorkspaceQueuesTheRunUntilAnInstanceFits(t *testing.T) {
	e, ns := newTestEngine(t, func(f *nsapitest.Fake) { f.CreateErrs = []error{full(), full()} })
	wf := initWorkflow(t, e, manifest)
	if err := setup(context.Background(), e, wf, newLogs()); err != nil {
		t.Fatalf("setup: %v", err)
	}
	if n := len(ns.Creates()); n != 3 {
		t.Fatalf("creates = %d, want two refusals then one instance", n)
	}
}

func TestARunThatNeverGetsRoomTimesOutSayingWhy(t *testing.T) {
	refusals := make([]error, 10_000)
	for i := range refusals {
		refusals[i] = full()
	}
	e, ns := newTestEngine(t, func(f *nsapitest.Fake) { f.CreateErrs = refusals })
	e.timeout = 50 * time.Millisecond
	wf := initWorkflow(t, e, manifest)
	err := setup(context.Background(), e, wf, newLogs())
	if !errors.Is(err, engine.ErrTimedOut) {
		t.Fatalf("err = %v, want a timeout", err)
	}
	if !strings.Contains(err.Error(), "had no room for `linux/arm64:4x8` within 50ms") || !strings.Contains(err.Error(), "used all of 32 vCPU") {
		t.Errorf("err = %q, want the wait and Namespace's last refusal", err)
	}
	if len(ns.Destroys()) != 0 {
		t.Errorf("destroyed %v; a run that never got room has no instance", ns.Destroys())
	}
}

func TestCancellingAQueuedRunStopsAsking(t *testing.T) {
	refusals := make([]error, 10_000)
	for i := range refusals {
		refusals[i] = full()
	}
	e, ns := newTestEngine(t, func(f *nsapitest.Fake) { f.CreateErrs = refusals })
	wf := initWorkflow(t, e, manifest)
	ctx, cancel := context.WithCancel(context.Background())
	go func() {
		for len(ns.Creates()) < 3 {
			time.Sleep(time.Millisecond)
		}
		cancel()
	}()
	if err := setup(ctx, e, wf, newLogs()); !errors.Is(err, context.Canceled) {
		t.Fatalf("err = %v, want the cancel", err)
	}
	n := len(ns.Creates())
	time.Sleep(20 * time.Millisecond)
	if after := len(ns.Creates()); after != n {
		t.Fatalf("%d creates after the cancel, want none", after-n)
	}
}

func TestTheSlotsReleaseDestroysAnInstanceSetupNeverTook(t *testing.T) {
	e, ns := newTestEngine(t, nil)
	wf := initWorkflow(t, e, manifest)
	slot, err := e.AcquireWorkflowSlot(context.Background(), wid, wf, engine.Wait)
	if err != nil {
		t.Fatal(err)
	}
	slot.Release()
	slot.Release()
	if got := ns.Destroys(); !slices.Equal(got, []string{nsapitest.InstanceID}) {
		t.Fatalf("destroyed %v, want the instance once", got)
	}
}

func TestAMachineTheWorkspaceNeverAllowsFailsAtOnceAsTheWorkflowsError(t *testing.T) {
	tooLarge := cpuMemory([2]int32{16, 32768}, [2]int32{}, [2]int32{8, 16384}, "requesting more machine resources than workspace quota allows (requesting 16x32, maximum 8x16)")
	e, ns := newTestEngine(t, func(f *nsapitest.Fake) { f.CreateErrs = []error{tooLarge} })
	wf := initWorkflow(t, e, manifest)
	err := setup(context.Background(), e, wf, newLogs())
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != engine.FailureClassUser {
		t.Fatalf("err = %v, want the workflow's own error", err)
	}
	if n := len(ns.Creates()); !strings.Contains(err.Error(), "maximum 8x16") || n != 1 {
		t.Fatalf("err = %v after %d creates, want Namespace's maximum after one try", err, n)
	}
}

func TestCreateRefusalsThatNeverClearFailAtOnceAsTheWorkflowsError(t *testing.T) {
	for name, tt := range map[string]struct {
		err    error
		reason engine.FailureReason
		says   string
	}{
		"unknown capacity": {status.Error(codes.ResourceExhausted, "out of something"), engine.FailureReasonResourceExhausted, "out of something"},
		"usage limit": {refusal(codes.ResourceExhausted, "usage", &computepb.UsageLimitsError{
			Used: &computepb.UsageLimitsError_Usage{ComputeUnitMinutes: 100}, Limits: &computepb.UsageLimitsError_Usage{ComputeUnitMinutes: 100},
		}), engine.FailureReasonQuotaDenied, "100 of its 100"},
		"platform": {refusal(codes.FailedPrecondition, "platform", &computepb.PlatformNotAllowedError{
			RequestedPlatform: "macos/arm64", AllowedPlatforms: []string{"linux/amd64"},
		}), engine.FailureReasonConfigurationFailed, "- `linux/amd64`"},
		"region": {refusal(codes.FailedPrecondition, "region", &computepb.NoEligibleRegionError{RequestedPlatform: "macos/arm64"}), engine.FailureReasonConfigurationFailed, "No region can run `macos/arm64`"},
	} {
		e, ns := newTestEngine(t, func(f *nsapitest.Fake) { f.CreateErrs = []error{tt.err} })
		wf := initWorkflow(t, e, manifest)
		err := setup(context.Background(), e, wf, newLogs())
		var failure *engine.WorkflowFailure
		if n := len(ns.Creates()); !errors.As(err, &failure) || failure.Class != engine.FailureClassUser || failure.Reason != tt.reason || n != 1 {
			t.Errorf("%s: err = %v after %d creates, want one user %s failure", name, err, n, tt.reason)
			continue
		}
		if !strings.Contains(err.Error(), tt.says) {
			t.Errorf("%s: err = %v, want it to say %q", name, err, tt.says)
		}
	}
}

func TestOtherCreateFailuresAreNotRetried(t *testing.T) {
	e, ns := newTestEngine(t, func(f *nsapitest.Fake) { f.CreateErrs = []error{status.Error(codes.InvalidArgument, "bad image")} })
	wf := initWorkflow(t, e, manifest)
	err := setup(context.Background(), e, wf, newLogs())
	var failure *engine.WorkflowFailure
	if n := len(ns.Creates()); !errors.As(err, &failure) || failure.Class != engine.FailureClassInfrastructure || n != 1 {
		t.Fatalf("err = %v after %d creates, want one infrastructure failure", err, n)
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
	e, ns := newTestEngine(t, nil)
	wf := initWorkflow(t, e, macosManifest)
	logs := newLogs()
	if err := setup(context.Background(), e, wf, logs); err != nil {
		t.Fatalf("SetupWorkflow: %v", err)
	}
	req := ns.Creates()[0]
	var selectors []string
	for _, l := range req.GetShape().GetSelectors() {
		selectors = append(selectors, l.GetName()+"="+l.GetValue())
	}
	if len(req.GetContainers()) != 0 || !slices.Equal(selectors, []string{"macos.version=26.x", "image.with=xcode-26"}) {
		t.Fatalf("created %v, want the bare machine with the workflow's selectors", req)
	}

	var names []string
	for _, s := range wf.Steps {
		names = append(names, s.Name())
	}
	install, deps := slices.Index(names, "Install Nix"), slices.Index(names, "Install dependencies")
	if install < 0 || deps < install || deps > userSteps(wf)[0] {
		t.Fatalf("steps %q: nix has to be installed before the dependencies, and both before the user's steps", names)
	}
	if cmd := wf.Steps[deps].Command(); !strings.Contains(cmd, "--profile "+hosts[nsapi.MacOS].profile) {
		t.Errorf("dependencies go to %q, want the mac profile", cmd)
	}

	if err := e.RunStep(context.Background(), wid, wf, userSteps(wf)[0], nil, logs); err != nil {
		t.Fatalf("RunStep: %v", err)
	}
	runs := ns.Runs()
	ran := runs[len(runs)-1]
	args := ran.GetCommand().GetCommand()
	mac := hosts[nsapi.MacOS]
	if n := len(args); ran.GetTargetContainerName() != "" || n < 3 || args[n-3] != "/bin/bash" || args[n-2] != "-lc" ||
		!slices.Contains(args, "asuser") || ran.GetCommand().GetCwd() != mac.workspace {
		t.Errorf("ran %v, want a login shell in the runner's session on the machine, in %s", ran, mac.workspace)
	}
	if home, set := envOf(ran)["HOME"]; set {
		t.Errorf("HOME = %q, but a mac run keeps the runner's own home", home)
	}
	if script := args[len(args)-1]; !strings.Contains(script, mac.profile+"/bin:"+mac.extraPath+":$PATH") {
		t.Errorf("command %q, want the run's profile and the installed nix first on PATH", script)
	}
}

func TestAMacWithoutDependenciesOrNixInstallsNothing(t *testing.T) {
	e, _ := newTestEngine(t, nil)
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

type fullDisk struct{ streams }

func (*fullDisk) DataWriter(int, string) io.Writer { return failingWriter{} }

type failingWriter struct{}

func (failingWriter) Write([]byte) (int, error) { return 0, errors.New("no space left on device") }

func TestASpindleThatCantKeepTheLogDoesntFailTheStep(t *testing.T) {
	e, _ := newTestEngine(t, func(f *nsapitest.Fake) {
		f.Run = steps(
			map[string][2]string{"go build ./...": {"built\n", "warning\n"}, "go test ./...": {"FAIL\n", ""}},
			map[string]int32{"go test ./...": 3},
		)
	})
	wf := initWorkflow(t, e, manifest)
	logs := &fullDisk{streams{out: map[string]*bytes.Buffer{}}}
	if err := setup(context.Background(), e, wf, logs); err != nil {
		t.Fatalf("SetupWorkflow: %v", err)
	}
	user := userSteps(wf)
	if err := e.RunStep(context.Background(), wid, wf, user[0], nil, logs); err != nil {
		t.Fatalf("a step that exited 0 failed because its log couldn't be written: %v", err)
	}
	err := e.RunStep(context.Background(), wid, wf, user[1], nil, logs)
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != engine.FailureClassUser || !strings.Contains(err.Error(), "exited with code 3") {
		t.Fatalf("err = %v, want the step's own exit code 3", err)
	}
}

func TestANamespaceOutageIsntTheReposTrustSetup(t *testing.T) {
	e, _ := newTestEngine(t, func(f *nsapitest.Fake) { f.ExchangeErr = status.Error(codes.Unavailable, "connection refused") })
	wf := initWorkflow(t, e, manifest)
	err := setup(context.Background(), e, wf, newLogs())
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != engine.FailureClassInfrastructure {
		t.Fatalf("err = %v, want an infrastructure failure", err)
	}
	if strings.Contains(err.Error(), "trust-relationships") {
		t.Fatalf("err = %v tells the owner to fix a trust relationship an outage has nothing to do with", err)
	}
}

func TestEachTryAsksForAnInstanceThatOutlivesTheRunFromWhenItsMade(t *testing.T) {
	e, ns := newTestEngine(t, func(f *nsapitest.Fake) { f.CreateErrs = []error{full(), full()} })
	e.capacityBackoff = backoff{first: 20 * time.Millisecond, max: 20 * time.Millisecond}
	wf := initWorkflow(t, e, manifest)
	start := time.Now()
	if err := setup(context.Background(), e, wf, newLogs()); err != nil {
		t.Fatalf("setup: %v", err)
	}
	creates := ns.Creates()
	first, last := creates[0].GetDeadline().AsTime(), creates[len(creates)-1].GetDeadline().AsTime()
	if first.Before(start.Add(e.timeout+deadlineGrace)) || !last.After(first) {
		t.Fatalf("deadlines %v then %v, want each a run and its grace from its own try", first, last)
	}
	if lifetime := ns.Exchanges()[0].GetDuration().AsDuration(); lifetime != 2*e.timeout+deadlineGrace {
		t.Fatalf("token lives %v, want the wait plus the run plus grace", lifetime)
	}
}

func TestAWorkflowTheEngineDidntInitialiseFailsRatherThanPanics(t *testing.T) {
	e, ns := newTestEngine(t, nil)
	for name, data := range map[string]any{"nil": nil, "other engine's": struct{ image string }{"alpine"}} {
		wf := initWorkflow(t, e, manifest)
		wf.Data = data
		err := setup(context.Background(), e, wf, newLogs())
		var failure *engine.WorkflowFailure
		if !errors.As(err, &failure) || failure.Class != engine.FailureClassInfrastructure {
			t.Errorf("%s: setup err = %v, want an infrastructure failure", name, err)
		}
		if len(ns.Exchanges()) != 0 {
			t.Errorf("%s: reached namespace without a plan", name)
		}
	}
}

func TestNewRefusesBadSettingsByName(t *testing.T) {
	good := config.NamespacePipelines{
		Enabled:         true,
		WorkflowTimeout: 20 * time.Minute,
		DefaultMachine:  "linux/amd64:2x4",
		DefaultImage:    "docker.io/nixos/nix:latest",
		IAMEndpoint:     "https://iam.namespaceapis.com",
		ComputeEndpoint: "https://us.compute.namespaceapis.com",
	}
	l := slog.New(slog.NewTextHandler(io.Discard, nil))
	if _, err := New(l, &config.Config{NamespacePipelines: good}); err != nil {
		t.Fatalf("New refused good settings: %v", err)
	}
	for name, bad := range map[string]func(*config.NamespacePipelines){
		"DEFAULT_MACHINE":  func(c *config.NamespacePipelines) { c.DefaultMachine = "linux/amd64" },
		"DEFAULT_IMAGE":    func(c *config.NamespacePipelines) { c.DefaultImage = "Not An Image!" },
		"IAM_ENDPOINT":     func(c *config.NamespacePipelines) { c.IAMEndpoint = "iam.namespaceapis.com" },
		"COMPUTE_ENDPOINT": func(c *config.NamespacePipelines) { c.ComputeEndpoint = "http://us.compute.namespaceapis.com" },
	} {
		cfg := good
		bad(&cfg)
		_, err := New(l, &config.Config{NamespacePipelines: cfg})
		if err == nil || !strings.Contains(err.Error(), "SPINDLE_NAMESPACE_PIPELINES_"+name) {
			t.Errorf("%s: New = %v, want it refused by name", name, err)
		}
	}
}

func TestTheSpindleNotTheEngineSetsTheRepoDID(t *testing.T) {
	e, _ := newTestEngine(t, nil)
	wf, err := e.InitWorkflow(workflow.WorkflowSpec{Name: "ci", Raw: manifest}, trigger)
	if err != nil {
		t.Fatal(err)
	}
	if wf.RepoDID != "" {
		t.Fatalf("RepoDID = %q, want it left to the spindle's runJob", wf.RepoDID)
	}
}

func setupErr(t *testing.T, raw string, script func(*nsapitest.Fake)) (error, *nsapitest.Fake) {
	t.Helper()
	e, ns := newTestEngine(t, script)
	wf := initWorkflow(t, e, raw)
	return setup(context.Background(), e, wf, newLogs()), ns
}

func wantFailure(t *testing.T, err error, class engine.FailureClass, says ...string) {
	t.Helper()
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Class != class {
		t.Fatalf("err = %v, want a %s failure", err, class)
	}
	for _, want := range says {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("err = %q, want it to say %q", err, want)
		}
	}
}

func TestSetupWaitsForTheJobContainerThenPreparesOnce(t *testing.T) {
	err, ns := setupErr(t, manifest, func(f *nsapitest.Fake) {
		f.WaitStatuses = []computepb.InstanceMetadata_Status{computepb.InstanceMetadata_CREATING, computepb.InstanceMetadata_RUNNING}
	})
	if err != nil {
		t.Fatal(err)
	}
	if runs := ns.Runs(); len(runs) != 1 || !strings.Contains(runs[0].GetCommand().GetCommand()[2], "mkdir -p") {
		t.Fatalf("ran %v, want the one mkdir", runs)
	}
}

func TestABadImageFailsAtOnceAsTheUsersErrorNamingTheImage(t *testing.T) {
	start := time.Now()
	err, ns := setupErr(t, manifest, func(f *nsapitest.Fake) {
		f.WaitStatuses = []computepb.InstanceMetadata_Status{computepb.InstanceMetadata_CREATING, computepb.InstanceMetadata_ERROR}
		f.WaitErr = status.Error(codes.Internal, "instance failed")
		f.ShutdownReasons = []*computepb.DescribeInstanceResponse_ShutdownReason{{ContainerName: "job", ContainerFailedReason: "ImagePullBackOff", ErrorMessage: "manifest unknown"}}
	})
	wantFailure(t, err, engine.FailureClassUser, "ghcr.io/example/ci:1", "manifest unknown", "arm64")
	if time.Since(start) > 5*time.Second || len(ns.Runs()) != 0 {
		t.Fatalf("took %v and ran %d commands, want an immediate failure", time.Since(start), len(ns.Runs()))
	}
}

func TestAnInstanceThatFailsOutsideTheContainerIsInfrastructure(t *testing.T) {
	err, _ := setupErr(t, macosManifest, func(f *nsapitest.Fake) {
		f.WaitStatuses = []computepb.InstanceMetadata_Status{computepb.InstanceMetadata_ERROR}
		f.ShutdownReasons = []*computepb.DescribeInstanceResponse_ShutdownReason{{ErrorMessage: "host lost"}}
	})
	wantFailure(t, err, engine.FailureClassInfrastructure, "host lost")
}

func TestAGrantWithoutExecSaysWhatTheGrantNeeds(t *testing.T) {
	err, _ := setupErr(t, manifest, func(f *nsapitest.Fake) {
		f.Run = func(context.Context, *computepb.RunCommandRequest, func(nsapitest.Output) error) (*int32, error) {
			return nil, status.Error(codes.PermissionDenied, "missing exec on instance")
		}
	})
	wantFailure(t, err, engine.FailureClassUser, `"exec"`, "every one of these actions")
}

func TestOneUnavailableFromCreateDoesntFailTheRun(t *testing.T) {
	err, ns := setupErr(t, manifest, func(f *nsapitest.Fake) {
		f.CreateErrs = []error{status.Error(codes.Unavailable, "connection reset")}
	})
	if err != nil {
		t.Fatal(err)
	}
	if n := len(ns.Creates()); n != 2 {
		t.Fatalf("%d creates, want the refused one retried once", n)
	}
}

func TestAMistypedWorkspaceSaysToCheckTheWorkspace(t *testing.T) {
	for _, code := range []codes.Code{codes.NotFound, codes.InvalidArgument} {
		err, _ := setupErr(t, manifest, func(f *nsapitest.Fake) { f.ExchangeErr = status.Error(code, "bad tenant") })
		wantFailure(t, err, engine.FailureClassUser, "namespace.workspace")
		if strings.Contains(err.Error(), "trust-relationships") {
			t.Errorf("%s: err = %v points at the trust relationship", code, err)
		}
	}
}

func TestAnExchangeOutageIsRetriedThenInfrastructure(t *testing.T) {
	err, ns := setupErr(t, manifest, func(f *nsapitest.Fake) {
		f.ExchangeErrs = []error{status.Error(codes.Unavailable, "down"), status.Error(codes.Internal, "oops")}
	})
	if err != nil || len(ns.Exchanges()) != 3 {
		t.Fatalf("err = %v after %d exchanges, want two transient failures retried", err, len(ns.Exchanges()))
	}
	err, _ = setupErr(t, manifest, func(f *nsapitest.Fake) { f.ExchangeErr = status.Error(codes.Unavailable, "down") })
	wantFailure(t, err, engine.FailureClassInfrastructure)
}

func TestDestroyingAnInstanceThatsAlreadyGoneSucceeds(t *testing.T) {
	e, ns := newTestEngine(t, func(f *nsapitest.Fake) { f.DestroyErr = status.Error(codes.NotFound, "no such instance") })
	wf := initWorkflow(t, e, manifest)
	if err := setup(context.Background(), e, wf, newLogs()); err != nil {
		t.Fatal(err)
	}
	if err := e.DestroyWorkflow(context.Background(), wid); err != nil {
		t.Fatalf("DestroyWorkflow = %v, want an instance that's already gone to count as destroyed", err)
	}
	if len(ns.Destroys()) != 1 {
		t.Fatalf("destroyed %v", ns.Destroys())
	}
}

func TestNoErrorCarriesTheWorkspaceToken(t *testing.T) {
	scripts := map[string]func(*nsapitest.Fake){
		"create refused": func(f *nsapitest.Fake) { f.CreateErrs = []error{status.Error(codes.InvalidArgument, "bad")} },
		"capacity":       func(f *nsapitest.Fake) { f.CreateErrs = []error{status.Error(codes.ResourceExhausted, "out")} },
		"no exec": func(f *nsapitest.Fake) {
			f.Run = func(context.Context, *computepb.RunCommandRequest, func(nsapitest.Output) error) (*int32, error) {
				return nil, status.Error(codes.PermissionDenied, "no")
			}
		},
		"instance failed": func(f *nsapitest.Fake) { f.WaitErr = status.Error(codes.Internal, "failed") },
		"no endpoint": func(f *nsapitest.Fake) {
			f.CreateResponse = func(*computepb.CreateInstanceRequest) *computepb.DescribeInstanceResponse {
				return &computepb.DescribeInstanceResponse{Metadata: &computepb.InstanceMetadata{InstanceId: "x"}}
			}
		},
	}
	for name, script := range scripts {
		err, ns := setupErr(t, manifest, script)
		if err == nil {
			t.Errorf("%s: setup succeeded", name)
			continue
		}
		if len(ns.Exchanges()) == 0 || strings.Contains(err.Error(), "ws-token") {
			t.Errorf("%s: err = %q carries the workspace token", name, err)
		}
	}
}

func TestTheShimsExitLineGivesTheRealCodeAndStaysOutOfTheLog(t *testing.T) {
	e, _ := newTestEngine(t, func(f *nsapitest.Fake) {
		f.Run = func(_ context.Context, req *computepb.RunCommandRequest, send func(nsapitest.Output) error) (*int32, error) {
			if !strings.Contains(strings.Join(req.GetCommand().GetCommand(), " "), "go test") {
				return nsapitest.Exit(0), nil
			}
			if err := send(nsapitest.Output{Stream: computepb.RunCommandResponse_STDERR, Data: "FAIL\n"}); err != nil {
				return nil, err
			}
			line := `time="2026-11-19T17:03:53Z" level=fatal msg="exec failed with exit code 3"` + "\n"
			if err := send(nsapitest.Output{Stream: computepb.RunCommandResponse_STDERR, Data: line}); err != nil {
				return nil, err
			}
			return nsapitest.Exit(1), nil
		}
	})
	wf := initWorkflow(t, e, manifest)
	logs := newLogs()
	if err := setup(context.Background(), e, wf, logs); err != nil {
		t.Fatal(err)
	}
	idx := userSteps(wf)[1]
	err := e.RunStep(context.Background(), wid, wf, idx, nil, logs)
	wantFailure(t, err, engine.FailureClassUser, "The step exited with code 3.")
	if got := logs.out[fmt.Sprintf("%d/stderr", idx)].String(); got != "FAIL\n" {
		t.Fatalf("stderr = %q, want the shim's line left out", got)
	}
}

func TestAShapeNamespaceDoesntSellIsTheUsersErrorWithTheNearestOne(t *testing.T) {
	err, _ := setupErr(t, manifest, func(f *nsapitest.Fake) {
		f.CreateErrs = []error{status.Error(codes.InvalidArgument, "invalid cpu/mem 4/8 expected in range ([1 2 4 8 10 12 16 32] / [2 4 16 32])")}
	})
	wantFailure(t, err, engine.FailureClassUser, "`linux/arm64:4x8` is not a machine Namespace offers.", "The nearest is `linux/arm64:4x16`.", "- 10\n- ... and 3 more")
}

func TestAnImageThatCantBePulledIsTheUsersError(t *testing.T) {
	err, _ := setupErr(t, manifest, func(f *nsapitest.Fake) {
		f.CreateErrs = []error{status.Error(codes.Internal, "failed to create instance: failed to resolve image ghcr.io/example/ci:1")}
	})
	wantFailure(t, err, engine.FailureClassUser, "Image `ghcr.io/example/ci:1` couldn't be pulled.")
}

func TestAnInvalidImageReferenceFailsTheManifest(t *testing.T) {
	_, err := parseManifest(strings.Replace(manifest, "ghcr.io/example/ci:1", `"Not A Valid Ref!!"`, 1), defaults{image: "debian"})
	var failure *engine.WorkflowFailure
	if !errors.As(err, &failure) || failure.Reason != engine.FailureReasonWorkflowInvalid || !strings.HasPrefix(err.Error(), "`Not A Valid Ref!!` is not a valid image reference.") {
		t.Fatalf("err = %v, want an invalid workflow naming the image", err)
	}
}

func TestErrorsPutTheProblemOnTheFirstLine(t *testing.T) {
	err, _ := setupErr(t, manifest, func(f *nsapitest.Fake) { f.ExchangeErr = status.Error(codes.NotFound, "tenant does not exist") })
	first, rest, ok := strings.Cut(err.Error(), "\n\n")
	if !ok || first != "Namespace workspace `tenant_abc` does not exist." || !strings.HasPrefix(rest, "Namespace said: tenant does not exist.") {
		t.Fatalf("err = %q", err)
	}
}

func TestBulletsStopAfterFive(t *testing.T) {
	if got := bullets([]string{"a", "b", "c", "d", "e", "f", "g"}); got != "- a\n- b\n- c\n- d\n- e\n- ... and 2 more" {
		t.Fatalf("bullets = %q", got)
	}
}

func TestASkippedCloneAddsNoStep(t *testing.T) {
	e, _ := newTestEngine(t, nil)
	wf, err := e.InitWorkflow(workflow.WorkflowSpec{Name: "ci", Raw: manifest, Clone: &workflow.CloneSpec{Skip: true}}, trigger)
	if err != nil {
		t.Fatalf("InitWorkflow: %v", err)
	}
	for _, step := range wf.Steps {
		if step.Name() == "" || step.Command() == "" {
			t.Fatalf("steps %v, want no empty clone step", wf.Steps)
		}
	}
}

func TestAStepCanceledByNamespaceAtTheDeadlineTimesOut(t *testing.T) {
	e, _ := newTestEngine(t, func(f *nsapitest.Fake) {
		f.Run = func(ctx context.Context, req *computepb.RunCommandRequest, _ func(nsapitest.Output) error) (*int32, error) {
			if !strings.Contains(strings.Join(req.GetCommand().GetCommand(), " "), "go test") {
				return nsapitest.Exit(0), nil
			}
			deadline, _ := ctx.Deadline()
			time.Sleep(time.Until(deadline) - 20*time.Millisecond)
			return nil, status.Error(codes.Canceled, "stream terminated by RST_STREAM with error code: CANCEL")
		}
	})
	wf := initWorkflow(t, e, manifest)
	logs := newLogs()
	if err := setup(context.Background(), e, wf, logs); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 200*time.Millisecond)
	defer cancel()
	if err := e.RunStep(ctx, wid, wf, userSteps(wf)[1], nil, logs); !errors.Is(err, engine.ErrTimedOut) {
		t.Fatalf("err = %v, want the workflow's timeout", err)
	}
}

func TestSettleOnlyWaitsForADeadlineThatsAboutToFire(t *testing.T) {
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Millisecond)
	defer cancel()
	settle(ctx, status.Error(codes.DeadlineExceeded, "deadline"))
	if ctx.Err() == nil {
		t.Fatal("settle returned before the deadline fired")
	}
	far, cancelFar := context.WithTimeout(context.Background(), time.Hour)
	defer cancelFar()
	start := time.Now()
	settle(far, status.Error(codes.Canceled, "canceled"))
	settle(context.Background(), status.Error(codes.DeadlineExceeded, "deadline"))
	if time.Since(start) > time.Second {
		t.Fatal("settle waited on a deadline that wasn't close")
	}
}

func setup(ctx context.Context, e *Engine, wf *models.Workflow, logs models.WorkflowLogger) error {
	if _, err := e.AcquireWorkflowSlot(ctx, wid, wf, engine.Wait); err != nil {
		return err
	}
	return e.SetupWorkflow(ctx, wid, wf, logs)
}
