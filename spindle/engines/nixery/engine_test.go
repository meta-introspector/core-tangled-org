package nixery

import (
	"context"
	"errors"
	"io"
	"runtime"
	"slices"
	"testing"
	"time"

	"github.com/docker/docker/api/types/container"
	"github.com/docker/docker/client"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/models"
)

func TestWorkflowImage(t *testing.T) {
	const registry = "nixery.example:5000"
	const defaults = "bash/coreutils/curl/diffutils/file/findutils/" +
		"gawk/git/gnugrep/gnused/gnutar/gzip/jq/nix/unzip/which/xz/zstd"

	prefix := registry + "/"
	if runtime.GOARCH == "arm64" {
		prefix += "arm64/"
	}

	t.Run("defaults", func(t *testing.T) {
		if got, want := workflowImage(nil, registry), prefix+defaults; got != want {
			t.Fatalf("workflowImage() = %q, want %q", got, want)
		}
	})

	t.Run("additional dependencies", func(t *testing.T) {
		deps := map[string][]string{
			"nixpkgs":                   {"nodejs", "go"},
			"github:example/some-flake": {"custom"},
		}
		want := prefix + "nodejs/go/" + defaults
		if got := workflowImage(deps, registry+"/"); got != want {
			t.Fatalf("workflowImage() = %q, want %q", got, want)
		}
	})
}

func TestNewDefersDockerClientUntilWorkflowSetup(t *testing.T) {
	t.Setenv("DOCKER_HOST", "tcp://127.0.0.1:2376")
	t.Setenv("DOCKER_TLS_VERIFY", "1")
	t.Setenv("DOCKER_CERT_PATH", t.TempDir())

	e, err := New(context.Background(), &config.Config{})
	if err != nil {
		t.Fatal(err)
	}
	if e.docker != nil {
		t.Fatal("docker client initialized during engine initialization")
	}
	if _, err := e.ensureDocker(); err == nil {
		t.Fatal("expected incomplete Docker TLS configuration to fail when first used")
	}
}

func TestDestroyWorkflowCleansUpAfterCancellation(t *testing.T) {
	e, err := New(context.Background(), &config.Config{})
	if err != nil {
		t.Fatal(err)
	}

	wid := models.WorkflowId{PipelineId: "pipeline", Name: "build.yml"}
	cleanedUp := make(chan error, 1)
	e.registerCleanup(wid, func(ctx context.Context) error {
		cleanedUp <- ctx.Err()
		return nil
	})

	canceled, cancel := context.WithCancel(context.Background())
	cancel()
	if err := e.DestroyWorkflow(canceled, wid); err != nil {
		t.Fatal(err)
	}

	select {
	case err := <-cleanedUp:
		if err != nil {
			t.Fatalf("cleanup ran with a dead context: %v", err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("cleanup did not run")
	}
}

// only ends when closed, like a hijacked exec attach nothing will write to
type hangingStream struct{ closed chan struct{} }

func newHangingStream() *hangingStream { return &hangingStream{closed: make(chan struct{})} }

func (s *hangingStream) Read([]byte) (int, error) {
	<-s.closed
	return 0, io.EOF
}

func (s *hangingStream) close() {
	select {
	case <-s.closed:
	default:
		close(s.closed)
	}
}

type failingStream struct{ err error }

func (s failingStream) Read([]byte) (int, error) { return 0, s.err }

func TestAwaitExecUnblocksWhenTheWorkflowContextEnds(t *testing.T) {
	stream := newHangingStream()
	ctx, cancel := context.WithCancel(context.Background())
	cancel()

	done := make(chan error, 1)
	go func() { done <- awaitExec(ctx, stream, stream.close) }()

	select {
	case err := <-done:
		if !errors.Is(err, context.Canceled) {
			t.Fatalf("awaitExec() = %v, want context.Canceled", err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("a cancelled workflow is still waiting on the exec stream")
	}
}

func TestAwaitExecReturnsWhenTheStreamEnds(t *testing.T) {
	stream := newHangingStream()

	done := make(chan error, 1)
	go func() { done <- awaitExec(context.Background(), stream, stream.close) }()
	stream.close()

	select {
	case err := <-done:
		if err != nil {
			t.Fatalf("awaitExec() = %v, want nil", err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("awaitExec did not return after the stream ended")
	}
}

func TestAwaitExecReturnsStreamErrors(t *testing.T) {
	broken := errors.New("stream broke")
	if err := awaitExec(context.Background(), failingStream{err: broken}, func() {}); !errors.Is(err, broken) {
		t.Fatalf("awaitExec() = %v, want %v", err, broken)
	}
}

type fakeContainers struct {
	client.APIClient
	stopErr error
	listed  []listedContainer
	removed chan removeCall
	release chan struct{}
}

type removeCall struct {
	id       string
	opts     container.RemoveOptions
	deadline time.Time
}

func newFakeContainers() *fakeContainers {
	return &fakeContainers{removed: make(chan removeCall, 8), release: make(chan struct{})}
}

func (d *fakeContainers) ContainerStop(context.Context, string, container.StopOptions) error {
	return d.stopErr
}

func (d *fakeContainers) ContainerRemove(ctx context.Context, id string, opts container.RemoveOptions) error {
	deadline, _ := ctx.Deadline()
	d.removed <- removeCall{id: id, opts: opts, deadline: deadline}
	select {
	case <-d.release:
		return nil
	case <-ctx.Done():
		return ctx.Err()
	}
}

func waitRemove(t *testing.T, d *fakeContainers) removeCall {
	t.Helper()
	select {
	case c := <-d.removed:
		return c
	case <-time.After(5 * time.Second):
		t.Fatal("container was never removed")
		return removeCall{}
	}
}

func TestDestroyWorkflowRemovesTheContainerWhenStopFails(t *testing.T) {
	e, err := New(context.Background(), &config.Config{})
	if err != nil {
		t.Fatal(err)
	}
	docker := newFakeContainers()
	close(docker.release)
	docker.stopErr = context.DeadlineExceeded
	e.docker = docker

	wid := models.WorkflowId{PipelineId: "pipeline", Name: "build.yml"}
	e.registerContainerCleanup(wid, "abc")
	if err := e.DestroyWorkflow(context.Background(), wid); err != nil {
		t.Fatal(err)
	}

	if c := waitRemove(t, docker); c.id != "abc" || !c.opts.Force {
		t.Fatalf("removed %q with force=%v, want abc forced", c.id, c.opts.Force)
	}
}

func TestDestroyWorkflowDoesNotWaitOnASlowRemove(t *testing.T) {
	e, err := New(context.Background(), &config.Config{})
	if err != nil {
		t.Fatal(err)
	}
	docker := newFakeContainers()
	defer close(docker.release)
	e.docker = docker

	wid := models.WorkflowId{PipelineId: "pipeline", Name: "build.yml"}
	e.registerContainerCleanup(wid, "abc")

	destroyed := make(chan struct{})
	go func() {
		e.DestroyWorkflow(context.Background(), wid)
		close(destroyed)
	}()

	c := waitRemove(t, docker)
	if left := time.Until(c.deadline); left <= teardownTimeout {
		t.Fatalf("remove has %v left, want more than the %v stop budget", left, teardownTimeout)
	}
	select {
	case <-destroyed:
	case <-time.After(5 * time.Second):
		t.Fatal("DestroyWorkflow is waiting on the container removal")
	}
}

type listedContainer struct {
	id     string
	state  string
	labels map[string]string
}

func (d *fakeContainers) ContainerList(_ context.Context, opts container.ListOptions) ([]container.Summary, error) {
	var out []container.Summary
	for _, c := range d.listed {
		if !opts.Filters.MatchKVList("label", c.labels) || !opts.Filters.ExactMatch("status", c.state) {
			continue
		}
		out = append(out, container.Summary{ID: c.id, State: c.state, Labels: c.labels})
	}
	return out, nil
}

func TestSweepRemovesOnlyExitedWorkflowContainers(t *testing.T) {
	e, err := New(context.Background(), &config.Config{})
	if err != nil {
		t.Fatal(err)
	}
	docker := newFakeContainers()
	close(docker.release)
	workflow := map[string]string{workflowLabel: "pipeline-build.yml"}
	docker.listed = []listedContainer{
		{id: "exited", state: "exited", labels: workflow},
		{id: "dead", state: "dead", labels: workflow},
		{id: "running", state: "running", labels: workflow},
		{id: "creating", state: "created", labels: workflow},
		{id: "someone-elses", state: "exited", labels: map[string]string{"app": "db"}},
	}
	e.docker = docker

	e.sweepContainers(context.Background())

	close(docker.removed)
	var removed []string
	for c := range docker.removed {
		removed = append(removed, c.id)
	}
	if want := []string{"exited", "dead"}; !slices.Equal(removed, want) {
		t.Fatalf("swept %v, want %v", removed, want)
	}
}
