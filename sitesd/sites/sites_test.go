package sites

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"context"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"tangled.org/core/gitutil"
)

type entry struct {
	name     string
	typ      byte
	linkname string
	body     string
}

func dir(name string) entry       { return entry{name: name, typ: tar.TypeDir} }
func reg(name, body string) entry { return entry{name: name, typ: tar.TypeReg, body: body} }
func link(name, target string) entry {
	return entry{name: name, typ: tar.TypeSymlink, linkname: target}
}

// tar reader surfaces the git archive pax global header
func fixtureArchive(t *testing.T, entries ...entry) []byte {
	t.Helper()
	var buf bytes.Buffer
	gz := gzip.NewWriter(&buf)
	tw := tar.NewWriter(gz)

	if err := tw.WriteHeader(&tar.Header{
		Name:       "pax_global_header",
		Typeflag:   tar.TypeXGlobalHeader,
		Format:     tar.FormatPAX,
		PAXRecords: map[string]string{"comment": "9d7184ed07b789e74726e1af20c3d4ab3410418e"},
	}); err != nil {
		t.Fatalf("writing pax global header: %v", err)
	}
	for _, e := range entries {
		hdr := &tar.Header{Name: e.name, Typeflag: e.typ, Mode: 0o644, Linkname: e.linkname, Size: int64(len(e.body))}
		switch e.typ {
		case tar.TypeDir:
			hdr.Mode = 0o755
		case tar.TypeSymlink:
			hdr.Mode = 0o777
		}
		if err := tw.WriteHeader(hdr); err != nil {
			t.Fatalf("writing header %q: %v", e.name, err)
		}
		if _, err := tw.Write([]byte(e.body)); err != nil {
			t.Fatalf("writing body %q: %v", e.name, err)
		}
	}
	if err := tw.Close(); err != nil {
		t.Fatal(err)
	}
	if err := gz.Close(); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func requireFile(t *testing.T, path, want string) {
	t.Helper()
	got, err := os.ReadFile(path)
	if err != nil {
		t.Errorf("reading %s: %v", path, err)
		return
	}
	if string(got) != want {
		t.Errorf("%s = %q, want %q", path, got, want)
	}
}

func requireAbsent(t *testing.T, dest string, names ...string) {
	t.Helper()
	for _, name := range names {
		path := filepath.Join(dest, filepath.FromSlash(name))
		if _, err := os.Lstat(path); !os.IsNotExist(err) {
			t.Errorf("%s exists (lstat err = %v), want nothing extracted there", name, err)
		}
	}
}

func requireOnlyDirsAndFiles(t *testing.T, dest string) {
	t.Helper()
	err := filepath.WalkDir(dest, func(p string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if !d.IsDir() && !d.Type().IsRegular() {
			t.Errorf("%s is %v, want only dirs and regular files", p, d.Type())
		}
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
}

func TestExtractTarGzSkipsCommittedSymlinks(t *testing.T) {
	dest := t.TempDir()
	archive := fixtureArchive(t,
		dir("repo-main/"),
		dir("repo-main/docs/"),
		reg("repo-main/docs/index.html", "<h1>hi</h1>\n"),
		reg("repo-main/docs/style.css", "body{}\n"),
		link("repo-main/docs/same.html", "index.html"),
		link("repo-main/docs/escape.html", "/etc/passwd"),
		link("repo-main/docs/up", ".."),
		dir("repo-main/tools/"),
		link("repo-main/tools/docs-link", "../docs"),
		reg("repo-main/tools/note.txt", "note\n"),
	)
	if err := extractTarGz(bytes.NewReader(archive), dest); err != nil {
		t.Fatalf("extractTarGz: %v", err)
	}

	requireFile(t, filepath.Join(dest, "docs", "index.html"), "<h1>hi</h1>\n")
	requireFile(t, filepath.Join(dest, "docs", "style.css"), "body{}\n")
	requireFile(t, filepath.Join(dest, "tools", "note.txt"), "note\n")
	requireAbsent(t, dest, "docs/same.html", "docs/escape.html", "docs/up", "tools/docs-link")
	requireOnlyDirsAndFiles(t, dest)
}

func TestExtractTarGzStillBlocksEscapeEntries(t *testing.T) {
	parent := t.TempDir()
	dest := filepath.Join(parent, "a", "b")
	if err := os.MkdirAll(dest, 0o755); err != nil {
		t.Fatal(err)
	}

	archive := fixtureArchive(t,
		reg("repo-main/../../evil.txt", "pwned\n"),
		reg("repo-main/ok.txt", "fine\n"),
	)
	if err := extractTarGz(bytes.NewReader(archive), dest); err != nil {
		t.Fatalf("extractTarGz: %v", err)
	}

	requireAbsent(t, parent, "evil.txt")
	requireFile(t, filepath.Join(dest, "ok.txt"), "fine\n")
}

func TestExtractTarGzRejectsEntriesGitCannotEmit(t *testing.T) {
	archive := fixtureArchive(t, entry{name: "repo-main/fifo", typ: tar.TypeFifo})
	if err := extractTarGz(bytes.NewReader(archive), t.TempDir()); err == nil {
		t.Fatal("extracting a fifo entry succeeded, want an unsupported-entry error")
	}
}

func TestExtractTarGzKnotArchiveOutput(t *testing.T) {
	repoPath := t.TempDir()
	if err := os.MkdirAll(filepath.Join(repoPath, "docs"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(filepath.Join(repoPath, "tools"), 0o755); err != nil {
		t.Fatal(err)
	}
	for path, body := range map[string]string{
		"docs/index.html": "<h1>hi</h1>\n",
		"docs/style.css":  "body{}\n",
		"tools/note.txt":  "note\n",
	} {
		if err := os.WriteFile(filepath.Join(repoPath, filepath.FromSlash(path)), []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	for path, target := range map[string]string{
		"docs/same.html":   "index.html",
		"docs/escape.html": "/etc/passwd",
		"docs/up":          "..",
		"docs-link":        "docs",
		"tools/docs-link":  "../docs",
	} {
		if err := os.Symlink(target, filepath.Join(repoPath, filepath.FromSlash(path))); err != nil {
			t.Fatal(err)
		}
	}
	for _, args := range [][]string{
		{"init", "-q", "-b", "main"},
		{"add", "-A"},
		{"-c", "user.name=nel", "-c", "user.email=noreply@nel.pet", "commit", "-qm", "Initial commit"},
	} {
		cmd := exec.Command("git", args...)
		cmd.Dir = repoPath
		if err := cmd.Run(); err != nil {
			t.Fatalf("git %v: %v", args, err)
		}
	}

	var body bytes.Buffer
	archive := gitutil.ArchiveParams{Rev: gitutil.RevHead, Format: gitutil.ArchiveTarGz}.Serve("squid")
	if err := gitutil.WriteArchive(context.Background(), &body, repoPath, archive); err != nil {
		t.Fatalf("writing archive: %v", err)
	}

	dest := t.TempDir()
	if err := extractTarGz(bytes.NewReader(body.Bytes()), dest); err != nil {
		t.Fatalf("extractTarGz: %v", err)
	}

	requireFile(t, filepath.Join(dest, "docs", "index.html"), "<h1>hi</h1>\n")
	requireFile(t, filepath.Join(dest, "docs", "style.css"), "body{}\n")
	requireFile(t, filepath.Join(dest, "tools", "note.txt"), "note\n")
	requireAbsent(t, dest, "docs/same.html", "docs/escape.html", "docs/up", "docs-link", "tools/docs-link")
	requireOnlyDirsAndFiles(t, dest)
}

func TestCollectFilesRequiresNonemptyDirectory(t *testing.T) {
	root := t.TempDir()
	file := filepath.Join(root, "index.html")
	if err := os.WriteFile(file, []byte("hello"), 0o644); err != nil {
		t.Fatal(err)
	}
	if _, err := collectFiles(file, "/index.html"); err == nil || !strings.Contains(err.Error(), "not a directory") {
		t.Fatalf("file deploy root error = %v, want rejection before SyncFiles", err)
	}
	empty := filepath.Join(root, "empty")
	if err := os.Mkdir(empty, 0o755); err != nil {
		t.Fatal(err)
	}
	if _, err := collectFiles(empty, "/empty"); err == nil || !strings.Contains(err.Error(), "contains no files") {
		t.Fatalf("empty deploy root error = %v, want rejection before SyncFiles", err)
	}
	if err := os.Symlink(file, filepath.Join(empty, "link")); err != nil {
		t.Fatal(err)
	}
	if _, err := collectFiles(empty, "/empty"); err == nil || !strings.Contains(err.Error(), "not a regular file") {
		t.Fatalf("symlink deploy entry error = %v, want rejection", err)
	}
	valid := filepath.Join(root, "valid")
	if err := os.Mkdir(valid, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(valid, "index.html"), []byte("hello"), 0o644); err != nil {
		t.Fatal(err)
	}
	got, err := collectFiles(valid, "/valid")
	if err != nil {
		t.Fatal(err)
	}
	if string(got["index.html"]) != "hello" {
		t.Fatalf("regular file missing: %v", got)
	}
}

func TestCollectFilesNamesTheConfiguredDirectory(t *testing.T) {
	archive := t.TempDir()
	if err := os.MkdirAll(filepath.Join(archive, "public", "empty"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(archive, "index.html"), []byte("hello"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink("index.html", filepath.Join(archive, "public", "link")); err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct{ dir, want string }{
		{"/does/not/exist", `deploy directory "/does/not/exist" does not exist`},
		{"/index.html", `deploy directory "/index.html" is not a directory`},
		{"/public/empty", `deploy directory "/public/empty" contains no files`},
		{"/public", `deploy entry "/public/link" is not a regular file`},
	} {
		_, err := collectFiles(filepath.Join(archive, filepath.FromSlash(tc.dir)), tc.dir)
		if err == nil || err.Error() != tc.want {
			t.Errorf("collectFiles(%q) error = %v, want %q", tc.dir, err, tc.want)
		}
		if err != nil && strings.Contains(err.Error(), archive) {
			t.Errorf("collectFiles(%q) error %q names the extraction directory", tc.dir, err)
		}
	}
}
