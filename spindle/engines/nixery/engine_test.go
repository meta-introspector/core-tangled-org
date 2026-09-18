package nixery

import (
	"context"
	"testing"
	"time"

	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/models"
)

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
