package nixery

import (
	"strings"
	"testing"

	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

// what a workflow can set to have git write out or send the clone's request headers
var workflowEnv = map[string]string{
	"GIT_TRACE2_EVENT":         "/tangled/workspace/trace.json",
	"GIT_TRACE2_CONFIG_PARAMS": "http.*.extraheader",
	"GIT_CONFIG_PARAMETERS":    "'http.proxy'='http://127.0.0.1:1'",
	"BASH_ENV":                 "/tangled/workspace/env.sh",
	"https_proxy":              "http://127.0.0.1:1",
	"LD_PRELOAD":               "/tangled/workspace/hook.so",
}

var trigger = workflow.TriggerMetadata{
	Kind: string(workflow.TriggerKindPush),
	Push: &workflow.PushTriggerData{NewSha: strings.Repeat("a", 40)},
	Repo: &workflow.TriggerRepo{Knot: "knot.example", Did: "did:plc:owner", RepoDid: new("did:plc:repo")},
}

func cloneStep() models.CloneStep {
	return models.BuildCloneStep(workflow.WorkflowSpec{}, trigger, false)
}

func envMap(envs EnvVars) map[string]string {
	m := map[string]string{}
	for _, kv := range envs {
		k, v, _ := strings.Cut(kv, "=")
		m[k] = v
	}
	return m
}

func TestTheCloneRunsWithOnlyItsOwnEnvironment(t *testing.T) {
	cfg := &config.Config{}
	cfg.Server.DockerSocket = "/run/docker.sock"
	e := &Engine{cfg: cfg}
	w := &models.Workflow{Environment: workflowEnv}
	unlocked := []secrets.UnlockedSecret{{Key: models.CloneTokenEnvVar, Value: "clone-token"}, {Key: "REPO_SECRET", Value: "s3"}}

	clone := envMap(e.stepEnv(w, cloneStep(), unlocked))
	want := cloneStep().Env(clonePath, unlocked)
	if len(clone) != len(want) {
		t.Errorf("the clone ran with %v, want only %v", clone, want)
	}
	for k, v := range want {
		if clone[k] != v {
			t.Errorf("clone %s = %q, want %q", k, clone[k], v)
		}
	}
	if strings.Contains(clone["PATH"], "nix-profile") {
		t.Errorf("the clone's PATH %q has the workflow's profile", clone["PATH"])
	}

	step := envMap(e.stepEnv(w, Step{environment: map[string]string{"STEP": "yes"}}, unlocked))
	for k, v := range workflowEnv {
		if step[k] != v {
			t.Errorf("a workflow step's %s = %q, want %q", k, step[k], v)
		}
	}
	if step["STEP"] != "yes" || step["REPO_SECRET"] != "s3" || step["DOCKER_HOST"] != "unix:///run/docker.sock" {
		t.Errorf("a workflow step ran with %v", step)
	}
}

// an empty clone step would still get a clone token minted for it
func TestASkippedCloneAddsNoStep(t *testing.T) {
	e := &Engine{cfg: &config.Config{}}
	spec := workflow.WorkflowSpec{Name: "ci", Raw: "steps: [{name: a, command: 'true'}]\n", Clone: &workflow.CloneSpec{Skip: true}}
	wf, err := e.InitWorkflow(spec, workflow.PipelineSpec{TriggerMetadata: &trigger})
	if err != nil {
		t.Fatalf("InitWorkflow: %v", err)
	}
	for _, step := range wf.Steps {
		if _, ok := step.(models.CloneStep); ok || step.Command() == "" {
			t.Fatalf("steps %v, want no clone step", wf.Steps)
		}
	}
}
