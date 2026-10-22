package knotclient

import (
	"context"
	"errors"
	"net/http"
	"strings"
	"testing"
)

func TestGetTree(t *testing.T) {
	c, k := testClient(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		q := r.URL.Query()
		if r.URL.Path != "/xrpc/org.tangled.git.getTree" || q.Get("repo") != string(testRepo) || q.Get("ref") != "abc" {
			t.Errorf("asked %s", r.URL)
		}
		switch q.Get("path") {
		case ".tangled/workflows":
			w.Write([]byte(`{"entries":[{"name":"ci.yaml","mode":"0100644","size":9,"lastCommit":{"hash":"x"}},{"name":"sub","mode":"0160000","size":0}]}`))
		case "bare":
			http.NotFound(w, r)
		default:
			w.WriteHeader(http.StatusNotFound)
			w.Write([]byte(`{"error":"PathNotFound","message":"path not found in repository tree"}`))
		}
	}), nil)

	got, err := c.GetTree(context.Background(), k, testRepo, "abc", ".tangled/workflows")
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 2 || got[0] != (TreeEntry{Name: "ci.yaml", Mode: "0100644", Size: 9}) || got[1].Mode != "0160000" {
		t.Errorf("entries = %+v", got)
	}
	if _, err := c.GetTree(context.Background(), k, testRepo, "abc", "nope"); !errors.Is(err, ErrPathNotFound) || errors.Is(err, ErrNotFound) {
		t.Errorf("missing dir err = %v, want only ErrPathNotFound", err)
	}
	if _, err := c.GetTree(context.Background(), k, testRepo, "abc", "bare"); err == nil || errors.Is(err, ErrPathNotFound) || errors.Is(err, ErrNotFound) {
		t.Errorf("bare 404 err = %v, want a plain error", err)
	}
}

func TestGetTreeOfAGoneRepoIsErrNotFound(t *testing.T) {
	c, k := testClient(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusNotFound)
		w.Write([]byte(`{"error":"RepoNotFound"}`))
	}), nil)
	if _, err := c.GetTree(context.Background(), k, testRepo, "abc", "x"); !errors.Is(err, ErrNotFound) {
		t.Errorf("err = %v, want ErrNotFound", err)
	}
}

func TestGetBlob(t *testing.T) {
	c, k := testClient(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		q := r.URL.Query()
		if r.URL.Path != "/xrpc/org.tangled.git.getBlob" || q.Get("repo") != string(testRepo) || q.Get("ref") != "abc" {
			t.Errorf("asked %s", r.URL)
		}
		switch q.Get("path") {
		case "ci.yaml":
			w.Write([]byte("engine: nixery\n"))
		case "big":
			w.Write([]byte(strings.Repeat("x", maxResponseBody+1)))
		case "limit":
			w.Write([]byte(strings.Repeat("x", maxResponseBody)))
		default:
			w.WriteHeader(http.StatusNotFound)
			w.Write([]byte(`{"error":"FileNotFound"}`))
		}
	}), nil)

	got, err := c.GetBlob(context.Background(), k, testRepo, "abc", "ci.yaml")
	if err != nil || string(got) != "engine: nixery\n" {
		t.Errorf("blob = %q, %v", got, err)
	}
	if got, err := c.GetBlob(context.Background(), k, testRepo, "abc", "limit"); err != nil || len(got) != maxResponseBody {
		t.Errorf("blob at the cap = %d bytes, %v, want it served", len(got), err)
	}
	if _, err := c.GetBlob(context.Background(), k, testRepo, "abc", "big"); !errors.Is(err, ErrBlobTooLarge) {
		t.Errorf("blob past the cap err = %v, want ErrBlobTooLarge", err)
	}
	if _, err := c.GetBlob(context.Background(), k, testRepo, "abc", "ghost"); !errors.Is(err, ErrPathNotFound) {
		t.Errorf("missing file err = %v, want ErrPathNotFound", err)
	}
}

func TestGetTagAndRefNotFound(t *testing.T) {
	c, k := testClient(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		q := r.URL.Query()
		switch {
		case r.URL.Path == "/xrpc/org.tangled.git.getTag" && q.Get("tag") == "v1":
			w.Write([]byte(`{"name":"v1","oid":"abc","message":"m","author":{}}`))
		case r.URL.Path == "/xrpc/org.tangled.git.getTag":
			w.WriteHeader(http.StatusNotFound)
			w.Write([]byte(`{"error":"RefNotFound"}`))
		default:
			w.WriteHeader(http.StatusNotFound)
			w.Write([]byte(`{"error":"BranchNotFound"}`))
		}
	}), nil)

	if oid, err := c.GetTag(context.Background(), k, testRepo, "v1"); err != nil || oid != "abc" {
		t.Errorf("tag = %q, %v", oid, err)
	}
	if _, err := c.GetTag(context.Background(), k, testRepo, "v2"); !errors.Is(err, ErrRefNotFound) {
		t.Errorf("missing tag err = %v, want ErrRefNotFound", err)
	}
	if _, err := c.GetBranch(context.Background(), k, testRepo, "nope"); !errors.Is(err, ErrRefNotFound) {
		t.Errorf("missing branch err = %v, want ErrRefNotFound", err)
	}
}
