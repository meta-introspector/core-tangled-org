package spindle

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/gitutil"
	"tangled.org/core/spindle/config"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
)

const defsWorkflow = "engine: nixery\n"

type defsFile struct{ name, mode, body string }

type defsKnot struct {
	srv *httptest.Server

	mu       sync.Mutex
	branches map[string]string
	tags     map[string]string
	trees    map[string][]defsFile
	requests []string
}

func newDefsKnot(t *testing.T) *defsKnot {
	t.Helper()
	k := &defsKnot{branches: map[string]string{}, tags: map[string]string{}, trees: map[string][]defsFile{}}
	k.srv = httptest.NewServer(http.HandlerFunc(k.serve))
	t.Cleanup(k.srv.Close)
	return k
}

func (k *defsKnot) host() string {
	u, _ := url.Parse(k.srv.URL)
	return u.Host
}

func (k *defsKnot) setBranch(repo syntax.DID, name, commit string) {
	k.mu.Lock()
	defer k.mu.Unlock()
	k.branches[repo.String()+"|"+name] = commit
}

func (k *defsKnot) setTag(repo syntax.DID, name, commit string) {
	k.mu.Lock()
	defer k.mu.Unlock()
	k.tags[repo.String()+"|"+name] = commit
}

func (k *defsKnot) setTree(repo syntax.DID, commit string, files ...defsFile) {
	k.mu.Lock()
	defer k.mu.Unlock()
	k.trees[repo.String()+"|"+commit] = files
}

func (k *defsKnot) asked() []string {
	k.mu.Lock()
	defer k.mu.Unlock()
	return append([]string(nil), k.requests...)
}

func (k *defsKnot) count(method string) int {
	n := 0
	for _, r := range k.asked() {
		if strings.HasPrefix(r, method+" ") {
			n++
		}
	}
	return n
}

func (k *defsKnot) serve(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	method := strings.TrimPrefix(r.URL.Path, "/xrpc/")
	k.mu.Lock()
	defer k.mu.Unlock()
	k.requests = append(k.requests, method+" "+q.Get("ref")+q.Get("name")+q.Get("tag")+" "+q.Get("path"))
	fail := func(status int, name string) {
		w.WriteHeader(status)
		json.NewEncoder(w).Encode(map[string]string{"error": name})
	}
	repo := q.Get("repo")
	switch method {
	case "com.atproto.repo.getRecord":
		json.NewEncoder(w).Encode(map[string]any{"value": map[string]any{"defaultBranch": "main"}})
	case "org.tangled.git.getBranch":
		hash, ok := k.branches[repo+"|"+q.Get("name")]
		if !ok {
			fail(http.StatusNotFound, "BranchNotFound")
			return
		}
		json.NewEncoder(w).Encode(map[string]string{"hash": hash})
	case "org.tangled.git.getTag":
		oid, ok := k.tags[repo+"|"+q.Get("tag")]
		if !ok {
			fail(http.StatusNotFound, "RefNotFound")
			return
		}
		json.NewEncoder(w).Encode(map[string]string{"oid": oid})
	case "org.tangled.git.getTree":
		files, ok := k.trees[repo+"|"+q.Get("ref")]
		if !ok || q.Get("path") != ".tangled/workflows" {
			fail(http.StatusNotFound, "PathNotFound")
			return
		}
		entries := []map[string]any{}
		for _, f := range files {
			entries = append(entries, map[string]any{"name": f.name, "mode": f.mode, "size": len(f.body)})
		}
		json.NewEncoder(w).Encode(map[string]any{"entries": entries})
	case "org.tangled.git.getBlob":
		for _, f := range k.trees[repo+"|"+q.Get("ref")] {
			if ".tangled/workflows/"+f.name == q.Get("path") {
				w.Write([]byte(f.body))
				return
			}
		}
		fail(http.StatusNotFound, "FileNotFound")
	default:
		fail(http.StatusNotFound, "MethodNotImplemented")
	}
}

func newDefsSpindle(t *testing.T, knot *defsKnot, repos ...syntax.DID) *Spindle {
	t.Helper()
	ctx := context.Background()
	d, err := db.Make(ctx, filepath.Join(t.TempDir(), "spindle.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { d.Close() })
	for i, repo := range repos {
		if err := d.AddRepo(db.Repo{Knot: knot.host(), Owner: "did:plc:owner", Rkey: syntax.RecordKey(fmt.Sprintf("repo%d", i)), RepoDid: repo}); err != nil {
			t.Fatal(err)
		}
	}
	cfg := &config.Config{}
	cfg.Server.RepoDir = filepath.Join(t.TempDir(), "repos")
	return &Spindle{db: d, cfg: cfg, knots: knotclient.New(identity.NewMockDirectory(), http.DefaultClient, true)}
}

func regular(name string) defsFile { return defsFile{name, "0100644", defsWorkflow} }

// the origin is a dead path on purpose, like a clone whose remote is gone
func cloneWithCommit(t *testing.T, s *Spindle, repo syntax.DID) (src, commit string) {
	t.Helper()
	src = newSourceRepo(t, "sha1")
	writeTestFile(t, filepath.Join(src, ".tangled/workflows/local.yaml"), defsWorkflow)
	commitEverything(t, src)
	commit = gitInDir(t, src, "rev-parse", "HEAD")
	path := s.newRepoPath(repo)
	if err := gitutil.SparseSync(context.Background(), src, path, commit, sparseWorkflowDir); err != nil {
		t.Fatal(err)
	}
	gitInDir(t, path, "remote", "set-url", "origin", filepath.Join(t.TempDir(), "gone"))
	return src, commit
}

func definitionNames(t *testing.T, s *Spindle, repo syntax.DID, ref string) (names []string, commits []string) {
	t.Helper()
	defs, err := s.ListWorkflowDefinitions(context.Background(), repo, ref)
	if err != nil {
		t.Fatal(err)
	}
	for _, d := range defs {
		names = append(names, d.Name)
		commits = append(commits, d.Source.File.Commit)
	}
	return names, commits
}

func TestDefinitionMissReadsTheLocalCloneWithoutTheKnotOrAFetch(t *testing.T) {
	knot := newDefsKnot(t)
	repo := syntax.DID("did:plc:defsrepo")
	s := newDefsSpindle(t, knot, repo)
	_, commit := cloneWithCommit(t, s, repo)

	names, commits := definitionNames(t, s, repo, commit)
	if len(names) != 1 || names[0] != "local.yaml" || commits[0] != commit {
		t.Fatalf("definitions = %v at %v, want local.yaml at %s", names, commits, commit)
	}
	if got := knot.asked(); len(got) != 0 {
		t.Fatalf("a clone that had the commit still cost the knot %v", got)
	}
}

func TestDefinitionMissWithoutTheCommitLocallyReadsTheKnot(t *testing.T) {
	knot := newDefsKnot(t)
	repo := syntax.DID("did:plc:defsrepo")
	s := newDefsSpindle(t, knot, repo)
	cloneWithCommit(t, s, repo)
	other := strings.Repeat("b", 40)
	knot.setTree(repo, other, regular("remote.yaml"))

	names, commits := definitionNames(t, s, repo, other)
	if len(names) != 1 || names[0] != "remote.yaml" || commits[0] != other {
		t.Fatalf("definitions = %v at %v, want remote.yaml at %s", names, commits, other)
	}
}

func TestDefinitionMissWithoutACloneReadsTheKnotAndNeverRunsGit(t *testing.T) {
	knot := newDefsKnot(t)
	repo := syntax.DID("did:plc:defsrepo")
	s := newDefsSpindle(t, knot, repo)
	commit := strings.Repeat("a", 40)
	knot.setTree(repo, commit, regular("ci.yaml"), regular("deploy.yaml"))
	t.Setenv("PATH", "")

	names, commits := definitionNames(t, s, repo, commit)
	if strings.Join(names, ",") != "ci.yaml,deploy.yaml" || commits[0] != commit {
		t.Fatalf("definitions = %v at %v", names, commits)
	}
	if knot.count("org.tangled.git.getTree") != 1 || knot.count("org.tangled.git.getBlob") != 2 {
		t.Fatalf("knot saw %v, want one getTree and a getBlob per file", knot.asked())
	}
	if _, err := os.Stat(s.newRepoPath(repo)); !os.IsNotExist(err) {
		t.Fatalf("a read made a clone dir: %v", err)
	}
}

func TestDefinitionKnotReadSkipsEverythingButRegularFiles(t *testing.T) {
	knot := newDefsKnot(t)
	repo := syntax.DID("did:plc:defsrepo")
	s := newDefsSpindle(t, knot, repo)
	commit := strings.Repeat("a", 40)
	knot.setTree(repo, commit,
		regular("ci.yaml"),
		defsFile{"exec.yaml", "0100755", defsWorkflow},
		defsFile{"link.yaml", "0120000", "/etc/passwd"},
		defsFile{"sub", "0160000", ""},
		defsFile{"nested", "0040000", ""},
	)
	t.Setenv("PATH", "")

	names, _ := definitionNames(t, s, repo, commit)
	if strings.Join(names, ",") != "ci.yaml,exec.yaml" {
		t.Fatalf("definitions = %v, want only the regular files", names)
	}
	if got := knot.count("org.tangled.git.getBlob"); got != 2 {
		t.Fatalf("%d blob reads, want one per regular file", got)
	}
}

func TestDefinitionKnotReadRefusesMoreFilesThanSpindleRuns(t *testing.T) {
	knot := newDefsKnot(t)
	repo := syntax.DID("did:plc:defsrepo")
	s := newDefsSpindle(t, knot, repo)
	t.Setenv("PATH", "")

	var files []defsFile
	for i := range maxWorkflowFiles + 1 {
		files = append(files, regular(fmt.Sprintf("w%03d.yaml", i)))
	}
	over := strings.Repeat("a", 40)
	knot.setTree(repo, over, files...)
	if _, err := s.ListWorkflowDefinitions(context.Background(), repo, over); !errors.Is(err, errTooManyWorkflowFiles) {
		t.Fatalf("%d files read with err = %v, want errTooManyWorkflowFiles", len(files), err)
	}
	if got := knot.count("org.tangled.git.getBlob"); got > maxWorkflowFiles {
		t.Fatalf("%d blobs read for a repo that gets refused", got)
	}

	exact := strings.Repeat("c", 40)
	knot.setTree(repo, exact, files[:maxWorkflowFiles]...)
	if names, _ := definitionNames(t, s, repo, exact); len(names) != maxWorkflowFiles {
		t.Fatalf("%d definitions, want %d", len(names), maxWorkflowFiles)
	}
}

func TestDefinitionKnotReadOfAMissingDirIsEmpty(t *testing.T) {
	knot := newDefsKnot(t)
	repo := syntax.DID("did:plc:defsrepo")
	s := newDefsSpindle(t, knot, repo)
	t.Setenv("PATH", "")

	names, _ := definitionNames(t, s, repo, strings.Repeat("a", 40))
	if len(names) != 0 {
		t.Fatalf("definitions = %v, want none", names)
	}
}

func TestDefinitionBranchRefsResolveToACommitBeforeReading(t *testing.T) {
	for _, ref := range []string{"HEAD", "", "main", "refs/heads/main"} {
		t.Run(ref, func(t *testing.T) {
			knot := newDefsKnot(t)
			repo := syntax.DID("did:plc:defsrepo")
			s := newDefsSpindle(t, knot, repo)
			commit := strings.Repeat("d", 40)
			knot.setBranch(repo, "main", commit)
			knot.setTree(repo, commit, regular("ci.yaml"))
			t.Setenv("PATH", "")

			names, commits := definitionNames(t, s, repo, ref)
			if len(names) != 1 || commits[0] != commit {
				t.Fatalf("definitions = %v at %v, want ci.yaml at %s", names, commits, commit)
			}
			for _, r := range knot.asked() {
				if strings.HasPrefix(r, "org.tangled.git.getTree") || strings.HasPrefix(r, "org.tangled.git.getBlob") {
					if !strings.Contains(r, " "+commit+" ") {
						t.Fatalf("%q read by something other than the resolved commit", r)
					}
				}
			}
		})
	}
}

func TestDefinitionBranchRefReadsLocallyAfterResolving(t *testing.T) {
	knot := newDefsKnot(t)
	repo := syntax.DID("did:plc:defsrepo")
	s := newDefsSpindle(t, knot, repo)
	_, commit := cloneWithCommit(t, s, repo)
	knot.setBranch(repo, "main", commit)

	_, commits := definitionNames(t, s, repo, "main")
	if commits[0] != commit {
		t.Fatalf("commit = %s, want %s", commits[0], commit)
	}
	if knot.count("org.tangled.git.getTree") != 0 || knot.count("org.tangled.git.getBlob") != 0 {
		t.Fatalf("knot saw %v, want only the branch lookup", knot.asked())
	}
}

func TestDescribeReadsTheSourceRepoNotTheTarget(t *testing.T) {
	knot := newDefsKnot(t)
	target, source := syntax.DID("did:plc:defstarget"), syntax.DID("did:plc:defssource")
	s := newDefsSpindle(t, knot, target, source)
	commit := strings.Repeat("a", 40)
	knot.setTree(source, commit, regular("fork.yaml"))
	t.Setenv("PATH", "")

	out, err := s.DescribeWorkflowDefinition(context.Background(), target, commit, source)
	if err != nil {
		t.Fatal(err)
	}
	if len(out.Workflows) != 1 || out.Workflows[0] != "fork.yaml" {
		t.Fatalf("workflows = %v, want the fork's", out.Workflows)
	}
}

func TestDefinitionTagRefsResolveToTheirCommitWithoutAClone(t *testing.T) {
	for _, ref := range []string{"v1.0", "refs/tags/v1.0"} {
		t.Run(ref, func(t *testing.T) {
			knot := newDefsKnot(t)
			repo := syntax.DID("did:plc:defsrepo")
			s := newDefsSpindle(t, knot, repo)
			commit := strings.Repeat("e", 40)
			knot.setTag(repo, "v1.0", commit)
			knot.setTree(repo, commit, regular("ci.yaml"))
			t.Setenv("PATH", "")

			names, commits := definitionNames(t, s, repo, ref)
			if len(names) != 1 || commits[0] != commit {
				t.Fatalf("definitions = %v at %v, want ci.yaml at %s", names, commits, commit)
			}
		})
	}
}

func TestDefinitionBareRefIsABranchBeforeATag(t *testing.T) {
	knot := newDefsKnot(t)
	repo := syntax.DID("did:plc:defsrepo")
	s := newDefsSpindle(t, knot, repo)
	branchCommit, tagCommit := strings.Repeat("1", 40), strings.Repeat("2", 40)
	knot.setBranch(repo, "release", branchCommit)
	knot.setTag(repo, "release", tagCommit)
	knot.setTree(repo, branchCommit, regular("ci.yaml"))
	knot.setTree(repo, tagCommit, regular("old.yaml"))
	t.Setenv("PATH", "")

	if names, _ := definitionNames(t, s, repo, "release"); len(names) != 1 || names[0] != "ci.yaml" {
		t.Fatalf("definitions = %v, want the branch's", names)
	}
	if got := knot.count("org.tangled.git.getTag"); got != 0 {
		t.Fatalf("%d tag lookups for a ref that is a branch", got)
	}
}

func TestDefinitionRefThatIsNeitherBranchNorTagFails(t *testing.T) {
	knot := newDefsKnot(t)
	repo := syntax.DID("did:plc:defsrepo")
	s := newDefsSpindle(t, knot, repo)
	t.Setenv("PATH", "")
	if _, err := s.ListWorkflowDefinitions(context.Background(), repo, "ghost"); err == nil {
		t.Fatal("an unknown ref resolved")
	}
}
