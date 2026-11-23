package namespace

import (
	"context"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"tangled.org/core/spindle/engines/namespace/nsapi"
	"tangled.org/core/spindle/models"
)

func runAll(t *testing.T, e *Engine, wf *models.Workflow) error {
	t.Helper()
	logs := newLogs()
	if err := setup(context.Background(), e, wf, logs); err != nil {
		t.Fatalf("SetupWorkflow: %v", err)
	}
	for i := range wf.Steps {
		if err := e.RunStep(context.Background(), wid, wf, i, nil, logs); err != nil {
			return err
		}
	}
	return nil
}

func TestAMacStepGetsTheRunnersOwnTempDir(t *testing.T) {
	e, ns := newTestEngine(t, nil)
	wf := initWorkflow(t, e, macosManifest)
	if err := runAll(t, e, wf); err != nil {
		t.Fatal(err)
	}
	args := ns.Runs()[len(ns.Runs())-1].GetCommand().GetCommand()
	if !strings.Contains(args[len(args)-1], hosts[nsapi.MacOS].prelude) {
		t.Errorf("ran %q, want TMPDIR set to the runner's temp dir", args[len(args)-1])
	}
}

func TestLinuxSetupIsRootAndStepsAreNot(t *testing.T) {
	e, ns := newTestEngine(t, nil)
	wf := initWorkflow(t, e, manifest)
	if err := runAll(t, e, wf); err != nil {
		t.Fatal(err)
	}
	runs := ns.Runs()
	prepare := runs[0].GetCommand().GetCommand()
	if prepare[0] != "bash" || !strings.Contains(prepare[len(prepare)-1], "/etc/passwd") {
		t.Errorf("prepared with %q, want root adding the step user", prepare)
	}
	if strings.Contains(prepare[len(prepare)-1], hosts[nsapi.Linux].profile) {
		t.Errorf("prepared with %q, but the profile is nix's to create as a link", prepare)
	}
	for _, r := range runs[1:] {
		if args := r.GetCommand().GetCommand(); args[0] != "chroot" {
			t.Errorf("ran %q as root, want every step as uid %s", args, hosts[nsapi.Linux].uid)
		}
	}
}

func TestTheScriptsPassShellcheck(t *testing.T) {
	shellcheck, err := exec.LookPath("shellcheck")
	if err != nil {
		t.Skip("no shellcheck")
	}
	scripts, err := filepath.Glob("scripts/*.sh")
	if err != nil || len(scripts) == 0 {
		t.Fatalf("found scripts %v (%v)", scripts, err)
	}
	if out, err := exec.Command(shellcheck, scripts...).CombinedOutput(); err != nil {
		t.Fatalf("shellcheck: %v\n%s", err, out)
	}
}
