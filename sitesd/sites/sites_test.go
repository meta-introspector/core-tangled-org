package sites

import (
	"context"
	"net/http"
	"net/http/cgi"
	"net/http/httptest"
	"os"
	"os/exec"
	"path"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"tangled.org/core/appview/models"
	"tangled.org/core/gitclient"
	"tangled.org/core/sitesd/config"
)

// a repo served by git http-backend, as the knot serves it over smart http
func fixtureRepo(t *testing.T) (*gitclient.Client, gitclient.Oid) {
	t.Helper()
	gitPath, err := exec.LookPath("git")
	if err != nil {
		t.Skip("no git binary")
	}
	root := t.TempDir()
	repo := filepath.Join(root, "repo")
	env := append(os.Environ(),
		"GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null",
		"GIT_AUTHOR_NAME=t", "GIT_AUTHOR_EMAIL=t@t", "GIT_COMMITTER_NAME=t", "GIT_COMMITTER_EMAIL=t@t")
	git := func(args ...string) string {
		t.Helper()
		cmd := exec.Command("git", args...)
		cmd.Dir = repo
		cmd.Env = env
		out, err := cmd.Output()
		if err != nil {
			t.Fatalf("git %v: %v", args, err)
		}
		return strings.TrimSpace(string(out))
	}
	if err := os.Mkdir(repo, 0o755); err != nil {
		t.Fatal(err)
	}
	git("init", "-q", "-b", "main")
	git("config", "uploadpack.allowFilter", "true")
	git("config", "uploadpack.allowAnySHA1InWant", "true")
	for name, mode := range map[string]os.FileMode{
		"index.html":        0o644,
		"public/index.html": 0o644,
		"public/style.css":  0o644,
		"public/run.sh":     0o755,
		"public/sub/a.txt":  0o644,
	} {
		p := filepath.Join(repo, filepath.FromSlash(name))
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(p, []byte(name), mode); err != nil {
			t.Fatal(err)
		}
	}
	for name, target := range map[string]string{
		"public/same.html":   "index.html",
		"public/escape.html": "/etc/passwd",
		"public/up":          "..",
		"links/only":         "../index.html",
	} {
		p := filepath.Join(repo, filepath.FromSlash(name))
		if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.Symlink(target, p); err != nil {
			t.Fatal(err)
		}
	}
	git("add", ".")
	git("commit", "-qm", "first")
	git("update-index", "--add", "--cacheinfo", "160000,"+git("rev-parse", "HEAD")+",public/mod")
	git("commit", "-qm", "submodule")

	srv := httptest.NewServer(&cgi.Handler{
		Path: gitPath,
		Args: []string{"http-backend"},
		Env:  []string{"GIT_PROJECT_ROOT=" + root, "GIT_HTTP_EXPORT_ALL=1", "GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null"},
	})
	t.Cleanup(srv.Close)
	c := gitclient.New(srv.Client(), srv.URL+"/repo", maxPackBytes)
	commit, err := c.Resolve(context.Background(), "main")
	if err != nil {
		t.Fatal(err)
	}
	return c, commit
}

func TestReadDeployDirKeepsOnlyRegularFiles(t *testing.T) {
	c, commit := fixtureRepo(t)
	for dir, want := range map[string][]string{
		"/public":     {"index.html", "run.sh", "style.css", "sub/a.txt"},
		"public/":     {"index.html", "run.sh", "style.css", "sub/a.txt"},
		"/public/sub": {"a.txt"},
		"/":           {"index.html", "public/index.html", "public/run.sh", "public/style.css", "public/sub/a.txt"},
	} {
		files, err := readDeployDir(context.Background(), c, commit, dir)
		if err != nil {
			t.Errorf("readDeployDir(%q): %v", dir, err)
			continue
		}
		var got []string
		for name, data := range files {
			got = append(got, name)
			if path.Join(strings.Trim(dir, "/"), name) != string(data) {
				t.Errorf("readDeployDir(%q)[%s] = %q", dir, name, data)
			}
		}
		slices.Sort(got)
		if !slices.Equal(got, want) {
			t.Errorf("readDeployDir(%q) = %q, want %q", dir, got, want)
		}
	}
}

func TestReadDeployDirNamesTheConfiguredDirectory(t *testing.T) {
	c, commit := fixtureRepo(t)
	for _, tc := range []struct{ dir, want string }{
		{"/does/not/exist", `deploy directory "/does/not/exist" does not exist`},
		{"/index.html", `deploy directory "/index.html" is not a directory`},
		{"/index.html/x", `deploy directory "/index.html/x" is not a directory`},
		{"/links", `deploy directory "/links" contains no files`},
		{"/../public", `deploy directory "/../public" escapes the repo`},
	} {
		_, err := readDeployDir(context.Background(), c, commit, tc.dir)
		if err == nil || err.Error() != tc.want {
			t.Errorf("readDeployDir(%q) error = %v, want %q", tc.dir, err, tc.want)
		}
	}
}

func TestDeployRefusesAKnotOnAnInternalAddress(t *testing.T) {
	var asked bool
	srv := httptest.NewTLSServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) { asked = true }))
	defer srv.Close()
	repo := &models.Repo{Knot: strings.TrimPrefix(srv.URL, "https://"), RepoDid: "did:plc:repo1"}
	err := Deploy(context.Background(), nil, &config.Config{}, repo, "main", "/")
	if err == nil || !strings.Contains(err.Error(), "refusing to dial 127.0.0.1") {
		t.Fatalf("Deploy = %v, want the dial to the loopback knot refused", err)
	}
	if asked {
		t.Error("the knot was asked anyway")
	}
}
