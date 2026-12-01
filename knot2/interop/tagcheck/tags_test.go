package tagcheck

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// this checks the tags on the other files, so it can't sit behind one
func TestEveryInteropTestFileIsBehindTheInteropTag(t *testing.T) {
	files, err := filepath.Glob(filepath.Join("..", "*_test.go"))
	if err != nil {
		t.Fatal(err)
	}
	if len(files) == 0 {
		t.Fatal("no interop test files found")
	}
	for _, file := range files {
		src, err := os.ReadFile(file)
		if err != nil {
			t.Fatal(err)
		}
		if first, _, _ := strings.Cut(string(src), "\n"); first != "//go:build interop" {
			t.Errorf("%s starts with %q, not //go:build interop", filepath.Base(file), first)
		}
	}
}
