package models

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"io"
	"net/http"
	"net/http/cgi"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"

	"tangled.org/core/spindle/secrets"
	"tangled.org/core/workflow"
)

func sp(s string) *string { return &s }

func TestBuildCloneStep_PushTrigger(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Clone: &workflow.CloneSpec{
			Depth:      1,
			Submodules: false,
			Skip:       false,
		},
	}
	tr := workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: &workflow.PushTriggerData{
			NewSha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
			OldSha: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
			Ref:    "refs/heads/main",
		},
		Repo: &workflow.TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(twf, tr, false)

	if step.Kind() != StepKindSystem {
		t.Errorf("Expected StepKindSystem, got %v", step.Kind())
	}

	if step.Name() != "Clone repository into workspace" {
		t.Errorf("Expected 'Clone repository into workspace', got '%s'", step.Name())
	}

	commands := step.Commands()
	if len(commands) != 10 {
		t.Errorf("Expected 10 commands, got %d", len(commands))
	}

	// Verify commands contain expected git operations
	allCmds := strings.Join(commands, " ")
	if !strings.Contains(allCmds, "git init --object-format=sha1") {
		t.Error("Commands should contain 'git init'")
	}
	if !strings.Contains(allCmds, "git remote add origin") {
		t.Error("Commands should contain 'git remote add origin'")
	}
	if !strings.Contains(allCmds, " fetch --depth=") {
		t.Error("Commands should contain 'git fetch'")
	}
	if !strings.Contains(allCmds, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa") {
		t.Error("Commands should contain commit SHA")
	}
	if !strings.Contains(allCmds, " checkout FETCH_HEAD") {
		t.Error("Commands should check out FETCH_HEAD")
	}
	if !strings.Contains(allCmds, "https://example.com/did:plc:boltless") {
		t.Error("Commands should contain expected repo URL")
	}
}

func TestBuildCloneStep_PullRequestTrigger(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Clone: &workflow.CloneSpec{
			Depth: 1,
			Skip:  false,
		},
	}
	tr := workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindPullRequest),
		PullRequest: &workflow.PullRequestTriggerData{
			SourceSha:    "cccccccccccccccccccccccccccccccccccccccc",
			SourceBranch: "feature-branch",
			TargetBranch: "main",
		},
		Repo: &workflow.TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(twf, tr, false)

	allCmds := strings.Join(step.Commands(), " ")
	if !strings.Contains(allCmds, "cccccccccccccccccccccccccccccccccccccccc") {
		t.Error("Commands should contain PR commit SHA")
	}
}

func TestBuildCloneStep_SourceRepo(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Clone: &workflow.CloneSpec{
			Depth: 1,
			Skip:  false,
		},
	}
	sourceRepoDid := "did:plc:fork"
	tr := workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindPullRequest),
		PullRequest: &workflow.PullRequestTriggerData{
			SourceSha:    "cccccccccccccccccccccccccccccccccccccccc",
			SourceBranch: "feature-branch",
			TargetBranch: "main",
		},
		Repo: &workflow.TriggerRepo{
			Knot:    "fork.example.com",
			Did:     "did:plc:user456",
			Repo:    sp("fork-repo"),
			RepoDid: &sourceRepoDid,
		},
		SourceRepo: &sourceRepoDid,
	}

	step := BuildCloneStep(twf, tr, false)

	allCmds := strings.Join(step.Commands(), " ")
	if !strings.Contains(allCmds, "https://fork.example.com/did:plc:fork") {
		t.Error("Commands should clone from source repo URL")
	}
	if strings.Contains(allCmds, "https://target.example.com/did:plc:target") {
		t.Error("Commands should not clone from target repo URL when sourceRepo is set")
	}
}

func TestBuildCloneStep_ManualTrigger(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Clone: &workflow.CloneSpec{
			Depth: 1,
			Skip:  false,
		},
	}
	tr := workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindManual),
		Manual: &workflow.ManualTriggerData{
			Sha:    "dddddddddddddddddddddddddddddddddddddddd",
			Inputs: nil,
		},
		Repo: &workflow.TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(twf, tr, false)

	allCmds := strings.Join(step.Commands(), " ")
	// Should still have basic git commands
	if !strings.Contains(allCmds, "git init") {
		t.Error("Commands should contain 'git init'")
	}
	if !strings.Contains(allCmds, " fetch --depth=") {
		t.Error("Commands should contain 'git fetch'")
	}
	// Manual triggers now carry an explicit SHA, which the fetch targets
	if !strings.Contains(allCmds, "dddddddddddddddddddddddddddddddddddddddd") {
		t.Error("Commands should contain the manual trigger SHA")
	}
}

func TestBuildCloneStep_SkipFlag(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Clone: &workflow.CloneSpec{
			Skip: true,
		},
	}
	tr := workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: &workflow.PushTriggerData{
			NewSha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		},
		Repo: &workflow.TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(twf, tr, false)

	// Empty step when skip is true
	if step.Name() != "" {
		t.Error("Expected empty step name when Skip is true")
	}
	if len(step.Commands()) != 0 {
		t.Errorf("Expected no commands when Skip is true, got %d commands", len(step.Commands()))
	}
}

func TestBuildCloneStep_DevMode(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Engine: "nixery",
		Clone: &workflow.CloneSpec{
			Depth: 1,
			Skip:  false,
		},
	}
	tr := workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: &workflow.PushTriggerData{
			NewSha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		},
		Repo: &workflow.TriggerRepo{
			Knot:    "knot.tngl.boltless.dev",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(twf, tr, true)

	// In dev mode, sslVerify should be disabled
	allCmds := strings.Join(step.Commands(), " ")
	if !strings.Contains(allCmds, "-c http.sslVerify=false") {
		t.Error("Expected sslVerify to be disabled in dev mode clone commands")
	}
}

func TestBuildCloneStep_DepthAndSubmodules(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Clone: &workflow.CloneSpec{
			Depth:      10,
			Submodules: true,
			Skip:       false,
		},
	}
	tr := workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: &workflow.PushTriggerData{
			NewSha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		},
		Repo: &workflow.TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(twf, tr, false)

	allCmds := strings.Join(step.Commands(), " ")
	if !strings.Contains(allCmds, "--depth=10") {
		t.Error("Commands should contain '--depth=10'")
	}

	if !strings.Contains(allCmds, "--recurse-submodules=yes") {
		t.Error("Commands should contain '--recurse-submodules=yes'")
	}
}

func TestBuildCloneStep_DefaultDepth(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Clone: &workflow.CloneSpec{
			Depth: 0, // Default should be 1
			Skip:  false,
		},
	}
	tr := workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: &workflow.PushTriggerData{
			NewSha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		},
		Repo: &workflow.TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(twf, tr, false)

	allCmds := strings.Join(step.Commands(), " ")
	if !strings.Contains(allCmds, "--depth=1") {
		t.Error("Commands should default to '--depth=1'")
	}
}

func TestBuildCloneStep_NilPushData(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Clone: &workflow.CloneSpec{
			Depth: 1,
			Skip:  false,
		},
	}
	tr := workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: nil, // Nil push data should create error step
		Repo: &workflow.TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(twf, tr, false)

	// Should return an error step
	if !strings.Contains(step.Name(), "error") {
		t.Error("Expected error in step name when push data is nil")
	}

	allCmds := strings.Join(step.Commands(), " ")
	if !strings.Contains(allCmds, "Failed to get clone info") {
		t.Error("Commands should contain error message")
	}
	if !strings.Contains(allCmds, "exit 1") {
		t.Error("Commands should exit with error")
	}
}

func TestBuildCloneStep_NilPRData(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Clone: &workflow.CloneSpec{
			Depth: 1,
			Skip:  false,
		},
	}
	tr := workflow.TriggerMetadata{
		Kind:        string(workflow.TriggerKindPullRequest),
		PullRequest: nil, // Nil PR data should create error step
		Repo: &workflow.TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(twf, tr, false)

	// Should return an error step
	if !strings.Contains(step.Name(), "error") {
		t.Error("Expected error in step name when pull request data is nil")
	}

	allCmds := strings.Join(step.Commands(), " ")
	if !strings.Contains(allCmds, "Failed to get clone info") {
		t.Error("Commands should contain error message")
	}
}

func TestBuildCloneStep_UnknownTriggerKind(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Clone: &workflow.CloneSpec{
			Depth: 1,
			Skip:  false,
		},
	}
	tr := workflow.TriggerMetadata{
		Kind: "unknown_trigger",
		Repo: &workflow.TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(twf, tr, false)

	// Should return an error step
	if !strings.Contains(step.Name(), "error") {
		t.Error("Expected error in step name for unknown trigger kind")
	}

	allCmds := strings.Join(step.Commands(), " ")
	if !strings.Contains(allCmds, "unknown trigger kind") {
		t.Error("Commands should contain error message about unknown trigger kind")
	}
}

func TestBuildCloneStep_NilCloneOpts(t *testing.T) {
	twf := workflow.WorkflowSpec{
		Clone: nil, // Nil clone options should use defaults
	}
	tr := workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: &workflow.PushTriggerData{
			NewSha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		},
		Repo: &workflow.TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			Repo:    sp("my-repo"),
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(twf, tr, false)

	// Should still work with default options
	if step.Kind() != StepKindSystem {
		t.Errorf("Expected StepKindSystem, got %v", step.Kind())
	}

	allCmds := strings.Join(step.Commands(), " ")
	if !strings.Contains(allCmds, "--depth=1") {
		t.Error("Commands should default to '--depth=1' when Clone is nil")
	}
	if !strings.Contains(allCmds, "git init") {
		t.Error("Commands should contain 'git init'")
	}
}

func TestBuildCloneStep_ScheduleTrigger(t *testing.T) {
	tr := workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindSchedule),
		Schedule: &workflow.ScheduleTriggerData{
			Sha:         "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
			Ref:         "refs/heads/main",
			ScheduledAt: "2026-08-10T09:00:00Z",
		},
		Repo: &workflow.TriggerRepo{
			Knot:    "example.com",
			Did:     "did:plc:user123",
			RepoDid: sp("did:plc:boltless"),
		},
	}

	step := BuildCloneStep(workflow.WorkflowSpec{}, tr, false)
	if commands := strings.Join(step.Commands(), " "); !strings.Contains(commands, "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee") {
		t.Fatalf("clone commands do not target scheduled SHA: %s", commands)
	}
}

func TestBuildCloneStep_ObjectFormat(t *testing.T) {
	for _, tt := range []struct {
		name   string
		sha    string
		format string
	}{
		{"sha1", strings.Repeat("a", 40), "sha1"},
		{"sha256", strings.Repeat("b", 64), "sha256"},
		{"empty", "", ""},
		{"abbreviated", "abc123", ""},
		{"short_sha1", strings.Repeat("a", 39), ""},
		{"long_sha1", strings.Repeat("a", 41), ""},
		{"short_sha256", strings.Repeat("b", 63), ""},
		{"long_sha256", strings.Repeat("b", 65), ""},
	} {
		t.Run(tt.name, func(t *testing.T) {
			tr := workflow.TriggerMetadata{
				Kind: string(workflow.TriggerKindPush),
				Push: &workflow.PushTriggerData{NewSha: tt.sha},
				Repo: &workflow.TriggerRepo{
					Knot:    "example.com",
					RepoDid: sp("did:plc:boltless"),
				},
			}
			step := BuildCloneStep(workflow.WorkflowSpec{}, tr, false)
			if step.Kind() != StepKindSystem {
				t.Fatalf("expected system step, got %v", step.Kind())
			}
			commands := step.Commands()
			if tt.format == "" {
				if step.Name() != "Clone repository into workspace (error)" {
					t.Errorf("expected error step, got %q", step.Name())
				}
				if len(commands) != 1 || commands[0] != "echo 'Failed to determine repo object format' && exit 1" {
					t.Fatalf("expected only an error command, got %q", commands)
				}
				return
			}
			if step.Name() != "Clone repository into workspace" {
				t.Errorf("unexpected step name: %q", step.Name())
			}
			if len(commands) != 10 {
				t.Fatalf("expected ten checkout commands, got %q", commands)
			}
			if want := "git init --object-format=" + tt.format + " --template="; commands[5] != want {
				t.Errorf("init command = %q, want %q", commands[5], want)
			}
			if want := "clone_git fetch --depth=1 origin " + tt.sha; commands[8] != want {
				t.Errorf("fetch = %q, want %q", commands[8], want)
			}
		})
	}
}

// a knot serving one repo over smart http, to the token only
type testKnot struct {
	knot     string
	sha      string
	seen     chan string
	lfsGone  *atomic.Bool
	lfsAsked *atomic.Bool
}

func newTestKnot(t *testing.T, token string) testKnot {
	t.Helper()
	execPath, err := exec.Command("git", "--exec-path").Output()
	if err != nil {
		t.Skip("git not available")
	}
	backend := filepath.Join(strings.TrimSpace(string(execPath)), "git-http-backend")
	if _, err := os.Stat(backend); err != nil {
		t.Skip("git-http-backend not available")
	}

	git := func(dir string, args ...string) string {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = dir
		cmd.Env = append(os.Environ(), "GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null")
		out, err := cmd.CombinedOutput()
		if err != nil {
			t.Fatalf("git %v: %v\n%s", args, err, out)
		}
		return strings.TrimSpace(string(out))
	}
	work, root := t.TempDir(), t.TempDir()
	git(work, "init", "-q", "--object-format=sha1")
	if err := os.WriteFile(filepath.Join(work, "README"), []byte("hello from the knot\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	// committed as a pointer by plain git, the knot below holds the object
	sum := sha256.Sum256([]byte(lfsObject))
	oid := hex.EncodeToString(sum[:])
	pointer := fmt.Sprintf("version https://git-lfs.github.com/spec/v1\noid sha256:%s\nsize %d\n", oid, len(lfsObject))
	for name, body := range map[string]string{".gitattributes": "*.bin filter=lfs diff=lfs merge=lfs -text\n", "model.bin": pointer} {
		if err := os.WriteFile(filepath.Join(work, name), []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	git(work, "add", "README", ".gitattributes", "model.bin")
	git(work, "-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "-m", "first")
	sha := git(work, "rev-parse", "HEAD")
	bare := filepath.Join(root, "did:plc:boltless")
	git(root, "clone", "-q", "--bare", work, bare)
	git(bare, "config", "uploadpack.allowAnySHA1InWant", "true")

	seen := make(chan string, 64)
	lfsGone, lfsAsked := new(atomic.Bool), new(atomic.Bool)
	cgiHandler := &cgi.Handler{Path: backend, Env: []string{"GIT_PROJECT_ROOT=" + root, "GIT_HTTP_EXPORT_ALL=1"}}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		got := r.Header.Get("Authorization")
		seen <- got
		if got != "Bearer "+token {
			http.Error(w, "no", http.StatusUnauthorized)
			return
		}
		switch r.URL.Path {
		case "/did:plc:boltless/info/lfs/objects/batch":
			lfsAsked.Store(true)
			w.Header().Set("Content-Type", "application/vnd.git-lfs+json")
			action := fmt.Sprintf(`"actions":{"download":{"href":%q}}`, "http://"+r.Host+"/did:plc:boltless/info/lfs/objects/"+oid)
			if lfsGone.Load() {
				action = `"error":{"code":404,"message":"gone"}`
			}
			fmt.Fprintf(w, `{"transfer":"basic","objects":[{"oid":%q,"size":%d,%s}]}`, oid, len(lfsObject), action)
		case "/did:plc:boltless/info/lfs/objects/" + oid:
			io.WriteString(w, lfsObject)
		default:
			cgiHandler.ServeHTTP(w, r)
		}
	}))
	t.Cleanup(srv.Close)
	return testKnot{
		knot:     strings.Replace(srv.Listener.Addr().String(), "127.0.0.1", "localhost", 1),
		sha:      sha,
		seen:     seen,
		lfsGone:  lfsGone,
		lfsAsked: lfsAsked,
	}
}

func (k testKnot) step() CloneStep {
	return BuildCloneStep(workflow.WorkflowSpec{}, workflow.TriggerMetadata{
		Kind: string(workflow.TriggerKindPush),
		Push: &workflow.PushTriggerData{NewSha: k.sha},
		Repo: &workflow.TriggerRepo{Knot: k.knot, Did: "did:plc:user123", RepoDid: sp("did:plc:boltless")},
	}, false)
}

func clone(step CloneStep, dir string, env map[string]string) ([]byte, error) {
	cmd := exec.Command("bash", "-c", step.Command())
	cmd.Dir = dir
	for k, v := range env {
		cmd.Env = append(cmd.Env, k+"="+v)
	}
	return cmd.CombinedOutput()
}

func runClone(t *testing.T, step CloneStep, dir string, env map[string]string) string {
	t.Helper()
	out, err := clone(step, dir, env)
	if err != nil {
		t.Fatalf("clone: %v\n%s", err, out)
	}
	return string(out)
}

func tokenIn(t *testing.T, token string, dirs ...string) []string {
	t.Helper()
	var found []string
	for _, dir := range dirs {
		_ = filepath.WalkDir(dir, func(path string, d os.DirEntry, err error) error {
			if err != nil || d.IsDir() {
				return nil
			}
			if body, err := os.ReadFile(path); err == nil && strings.Contains(string(body), token) {
				found = append(found, path)
			}
			return nil
		})
	}
	return found
}

const (
	cloneToken = "clone-token-for-the-repo"
	lfsObject  = "weights the knot keeps in lfs\n"
)

func cloneSecrets() []secrets.UnlockedSecret {
	return []secrets.UnlockedSecret{{Key: CloneTokenEnvVar, Value: cloneToken}, {Key: "REPO_SECRET", Value: "s3"}}
}

func TestTheCloneChecksOutTheCommitWithItsToken(t *testing.T) {
	knot := newTestKnot(t, cloneToken)
	step := knot.step()
	if strings.Contains(step.Command(), cloneToken) {
		t.Fatal("the token is in the command text")
	}
	dir := t.TempDir()
	out := runClone(t, step, dir, step.Env(os.Getenv("PATH"), cloneSecrets()))

	readme, err := os.ReadFile(filepath.Join(dir, "README"))
	if err != nil || string(readme) != "hello from the knot\n" {
		t.Fatalf("README = %q, %v\n%s", readme, err, out)
	}
	if got := <-knot.seen; got != "Bearer "+cloneToken {
		t.Fatalf("the knot saw %q", got)
	}
	if strings.Contains(out, cloneToken) {
		t.Fatalf("the clone printed its token:\n%s", out)
	}
	if found := tokenIn(t, cloneToken, dir); len(found) > 0 {
		t.Fatalf("the token was left in %v", found)
	}
}

func TestTheCloneGetsOnlyTheTokenFromItsSecrets(t *testing.T) {
	env := BuildCloneStep(workflow.WorkflowSpec{}, workflow.TriggerMetadata{}, false).Env("/bin", cloneSecrets())
	if env[CloneTokenEnvVar] != cloneToken {
		t.Errorf("token = %q", env[CloneTokenEnvVar])
	}
	if _, ok := env["REPO_SECRET"]; ok {
		t.Error("the clone got the repo's other secrets")
	}
	if env["GIT_CONFIG_NOSYSTEM"] != "1" || env["GIT_CONFIG_GLOBAL"] != "/dev/null" {
		t.Errorf("git config isn't limited to the clone's own: %v", env)
	}
}

func TestTheCloneFetchesLfsFilesWithItsToken(t *testing.T) {
	if _, err := exec.LookPath("git-lfs"); err != nil {
		t.Skip("git-lfs not available")
	}
	knot := newTestKnot(t, cloneToken)
	dir := t.TempDir()
	step := knot.step()
	runClone(t, step, dir, step.Env(os.Getenv("PATH"), cloneSecrets()))

	if got, err := os.ReadFile(filepath.Join(dir, "model.bin")); err != nil || string(got) != lfsObject {
		t.Fatalf("model.bin = %q, %v, want the lfs object", got, err)
	}
	status := exec.Command("git", "status", "--porcelain")
	status.Dir = dir
	status.Env = append(os.Environ(), "GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null")
	if out, err := status.CombinedOutput(); err != nil || len(out) > 0 {
		t.Fatalf("after the clone git status says %q, %v", out, err)
	}
	if found := tokenIn(t, cloneToken, dir); len(found) > 0 {
		t.Fatalf("the token was left in %v", found)
	}
}

func TestAFailedLfsDownloadFailsTheCloneAndLeavesNoTokenBehind(t *testing.T) {
	if _, err := exec.LookPath("git-lfs"); err != nil {
		t.Skip("git-lfs not available")
	}
	knot := newTestKnot(t, cloneToken)
	knot.lfsGone.Store(true)
	dir := t.TempDir()
	step := knot.step()
	// git-lfs leaves the pointer and writes an error log, which carries its whole env
	out, err := clone(step, dir, step.Env(os.Getenv("PATH"), cloneSecrets()))
	if !knot.lfsAsked.Load() {
		t.Fatalf("the clone never asked the knot for its lfs objects:\n%s", out)
	}
	if err == nil {
		t.Errorf("the clone exited 0 without its lfs objects:\n%s", out)
	}
	if found := tokenIn(t, cloneToken, dir); len(found) > 0 {
		t.Fatalf("the token was left in %v", found)
	}
}

func TestACloneThatCannotFetchFails(t *testing.T) {
	knot := newTestKnot(t, cloneToken)
	for name, tc := range map[string]struct{ sha, token string }{
		"an unreachable commit": {strings.Repeat("e", 40), cloneToken},
		"a refused token":       {knot.sha, "not-the-clone-token"},
	} {
		t.Run(name, func(t *testing.T) {
			k := knot
			k.sha = tc.sha
			step := k.step()
			dir := t.TempDir()
			env := step.Env(os.Getenv("PATH"), []secrets.UnlockedSecret{{Key: CloneTokenEnvVar, Value: tc.token}})
			if out, err := clone(step, dir, env); err == nil {
				t.Errorf("the clone exited 0:\n%s", out)
			}
			if _, err := os.Stat(filepath.Join(dir, "README")); err == nil {
				t.Error("the clone checked out a commit it never fetched")
			}
		})
	}
}

// what an image or an earlier run could leave behind: system and user git config, a .git with
// config and hooks in the workspace. none of it may see the token or steer the fetch
func TestTheCloneReadsNoGitConfigItDidNotWrite(t *testing.T) {
	knot := newTestKnot(t, cloneToken)
	step := knot.step()
	planted, dir := t.TempDir(), t.TempDir()
	trace := filepath.Join(planted, "trace2.json")
	hooked := filepath.Join(planted, "hook-env")
	config := "[trace2]\n\teventTarget = " + trace + "\n\tconfigParams = http.*.extraheader\n" +
		"[http]\n\tproxy = http://127.0.0.1:1\n[core]\n\thooksPath = " + filepath.Join(planted, "hooks") + "\n"
	write := func(path, body string, mode os.FileMode) {
		t.Helper()
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(body), mode); err != nil {
			t.Fatal(err)
		}
	}
	hook := "#!/bin/sh\nenv > " + hooked + "\n"
	write(filepath.Join(planted, "system-gitconfig"), config, 0o644)
	write(filepath.Join(planted, "xdg", "git", "config"), config, 0o644)
	write(filepath.Join(planted, "hooks", "post-checkout"), hook, 0o755)
	write(filepath.Join(planted, "hooks", "reference-transaction"), hook, 0o755)
	write(filepath.Join(dir, ".git", "config"), config, 0o644)
	write(filepath.Join(dir, ".git", "hooks", "post-checkout"), hook, 0o755)

	env := step.Env(os.Getenv("PATH"), cloneSecrets())
	// an image's /etc/gitconfig and default user config, as git would find them
	env["GIT_CONFIG_SYSTEM"] = filepath.Join(planted, "system-gitconfig")
	env["XDG_CONFIG_HOME"] = filepath.Join(planted, "xdg")
	runClone(t, step, dir, env)

	if _, err := os.Stat(filepath.Join(dir, "README")); err != nil {
		t.Fatalf("the clone didn't check out: %v", err)
	}
	if _, err := os.Stat(hooked); err == nil {
		t.Error("a planted hook ran")
	}
	if found := tokenIn(t, cloneToken, dir, planted); len(found) > 0 {
		t.Fatalf("the token reached %v", found)
	}
}
