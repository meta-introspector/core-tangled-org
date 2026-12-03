package namespace

import (
	"context"
	"path"
	"strings"
	"testing"

	computepb "buf.build/gen/go/namespace/cloud/protocolbuffers/go/proto/namespace/cloud/compute/v1beta"
	"tangled.org/core/spindle/engines/namespace/nsapi"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/secrets"
)

var cloneSecrets = []secrets.UnlockedSecret{{Key: models.CloneTokenEnvVar, Value: "clone-token"}, {Key: "REPO_SECRET", Value: "s3"}}

func runCloneStep(t *testing.T, raw string) (models.CloneStep, *computepb.RunCommandRequest) {
	t.Helper()
	e, ns := newTestEngine(t, nil)
	wf := initWorkflow(t, e, raw)
	if err := setup(context.Background(), e, wf, newLogs()); err != nil {
		t.Fatalf("SetupWorkflow: %v", err)
	}
	for i, s := range wf.Steps {
		if clone, ok := s.(models.CloneStep); ok {
			if err := e.RunStep(context.Background(), wid, wf, i, cloneSecrets, newLogs()); err != nil {
				t.Fatal(err)
			}
			return clone, ns.Runs()[len(ns.Runs())-1]
		}
	}
	t.Fatal("the workflow has no clone step")
	return models.CloneStep{}, nil
}

func TestTheCloneRunsWithOnlyItsOwnEnvironment(t *testing.T) {
	raw := strings.Replace(manifest, "  SHARED: workflow\n", "  SHARED: workflow\n  GIT_TRACE2_EVENT: /tangled/workspace/trace.json\n", 1)
	clone, run := runCloneStep(t, raw)

	h := hosts[nsapi.Linux]
	env := envOf(run)
	want := clone.Env(h.clonePath(false), cloneSecrets)
	if len(env) != len(want) {
		t.Errorf("the clone ran with %v, want only %v", env, want)
	}
	for k, v := range want {
		if env[k] != v {
			t.Errorf("clone %s = %q, want %q", k, env[k], v)
		}
	}
	if !strings.HasPrefix(env["PATH"], "/usr/local/sbin:") {
		t.Errorf("the clone's PATH %q doesn't start with the image's own bin dirs", env["PATH"])
	}
	args := run.GetCommand().GetCommand()
	if script := args[len(args)-1]; strings.Contains(script, h.profile) {
		t.Errorf("the clone ran %q, with the workflow's profile on PATH", script)
	}
	if args[0] != "chroot" {
		t.Errorf("the clone ran as %q, want the step user", args)
	}
}

func TestTheCloneSkipsTheLoginShellOnEveryHost(t *testing.T) {
	for name, raw := range map[string]string{"linux": manifest, "macos": macosManifest} {
		_, run := runCloneStep(t, raw)
		args := run.GetCommand().GetCommand()
		if n := len(args); n < 3 || path.Base(args[n-3]) != "bash" || args[n-2] != "-c" {
			t.Errorf("the %s clone ran %q, want bash -c so no startup file runs before it", name, args[:len(args)-1])
		}
	}
}

func TestTheCloneLeavesACachedNixOffItsPath(t *testing.T) {
	raw := strings.Replace(manifest, "  machine: linux/arm64:4x8\n", "  machine: linux/arm64:4x8\n  cache:\n    nix: true\n", 1)
	_, run := runCloneStep(t, raw)
	if path := envOf(run)["PATH"]; strings.Contains(path, "/nix") {
		t.Errorf("the clone's PATH %q reaches into /nix, which earlier runs could write", path)
	}
}
