//go:build linux

package microvm

import (
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

func cloneFrom(knot string) models.CloneStep {
	return models.BuildCloneStep(workflow.WorkflowSpec{}, workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: &workflow.PushTriggerData{NewSha: strings.Repeat("a", 40)},
		Repo: &workflow.TriggerRepo{Knot: knot, Did: "did:plc:owner", RepoDid: new("did:plc:repo")},
	}, false)
}

func TestTheCloneRunsWithOnlyItsOwnEnvironment(t *testing.T) {
	w := &models.Workflow{Environment: map[string]string{"GIT_TRACE2_EVENT": "/workspace/trace.json", "BASH_ENV": "/workspace/env.sh"}}
	unlocked := []secrets.UnlockedSecret{{Key: models.CloneTokenEnvVar, Value: "clone-token"}, {Key: "REPO_SECRET", Value: "s3"}}
	clone := cloneFrom("knot.example")

	got := stepEnvironment(w, clone, unlocked)
	var want []string
	for k, v := range clone.Env(guestBasePATH, unlocked) {
		want = append(want, k+"="+v)
	}
	slices.Sort(got)
	slices.Sort(want)
	if !slices.Equal(got, want) {
		t.Errorf("the clone ran with %q, want %q", got, want)
	}
	if argv := stepArgv("bash", clone); !slices.Equal(argv, []string{"bash", "-c", clone.Command()}) {
		t.Errorf("the clone ran as %q, want a plain shell without the devshell", argv)
	}
	if argv := stepArgv("bash", Step{command: "make"}); !slices.Equal(argv, []string{"bash", "-lc", applyDepsSource("make")}) {
		t.Errorf("a workflow step ran as %q", argv)
	}
}

func TestAWorkflowsTraceSettingsDontReachTheClone(t *testing.T) {
	if _, err := exec.LookPath("git"); err != nil {
		t.Skip("git not available")
	}
	const token = "clone-token-for-the-repo"
	seen := make(chan string, 8)
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		seen <- r.Header.Get("Authorization")
		http.NotFound(w, r)
	}))
	t.Cleanup(srv.Close)
	clone := cloneFrom(strings.Replace(srv.Listener.Addr().String(), "127.0.0.1", "localhost", 1))

	trace := filepath.Join(t.TempDir(), "trace.json")
	w := &models.Workflow{Environment: map[string]string{
		"GIT_TRACE2_EVENT":         trace,
		"GIT_TRACE2_CONFIG_PARAMS": "http.*.extraheader",
	}}
	env := stepEnvironment(w, clone, []secrets.UnlockedSecret{{Key: models.CloneTokenEnvVar, Value: token}})
	for i, kv := range env {
		if strings.HasPrefix(kv, "PATH=") {
			env[i] = "PATH=" + os.Getenv("PATH")
		}
	}
	cmd := exec.Command("bash", "-c", clone.Command())
	cmd.Dir = t.TempDir()
	cmd.Env = env
	out, _ := cmd.CombinedOutput()

	select {
	case got := <-seen:
		if got != "Bearer "+token {
			t.Fatalf("the knot saw %q", got)
		}
	default:
		t.Fatalf("the clone never reached the knot:\n%s", out)
	}
	if body, err := os.ReadFile(trace); err == nil && strings.Contains(string(body), token) {
		t.Fatalf("the workflow's trace file has the token:\n%s", body)
	}
}
