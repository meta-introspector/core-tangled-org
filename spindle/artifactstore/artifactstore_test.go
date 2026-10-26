package artifactstore

import (
	"context"
	"errors"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	spindleconfig "tangled.org/core/spindle/config"
)

type memoryStore struct {
	objects map[string][]byte
	putErr  error
	openErr error
}

func (s *memoryStore) Put(_ context.Context, ref string, r io.Reader) error {
	if s.putErr != nil {
		return s.putErr
	}
	data, err := io.ReadAll(r)
	if err != nil {
		return err
	}
	s.objects[ref] = data
	return nil
}

func (s *memoryStore) Open(_ context.Context, ref string) (io.ReadCloser, error) {
	if s.openErr != nil {
		return nil, s.openErr
	}
	data, ok := s.objects[ref]
	if !ok {
		return nil, os.ErrNotExist
	}
	return io.NopCloser(strings.NewReader(string(data))), nil
}

func (s *memoryStore) Delete(_ context.Context, ref string) error {
	delete(s.objects, ref)
	return nil
}

func putErrs(results []PutResult) []error {
	var errs []error
	for _, result := range results {
		if result.Err != nil {
			errs = append(errs, result.Err)
		}
	}
	return errs
}

func TestStoresDiskRoundTrip(t *testing.T) {
	root := t.TempDir()
	stores, err := NewStores(spindleconfig.ArtifactStores{
		Disk: spindleconfig.ArtifactStoreDisk{Dir: root},
	}, "", "")
	if err != nil {
		t.Fatal(err)
	}

	source := filepath.Join(t.TempDir(), "source.log")
	if err := os.WriteFile(source, []byte("hello world log content"), 0o644); err != nil {
		t.Fatal(err)
	}
	if errs := putErrs(stores.PutFile(context.Background(), "logs/test.log", source)); len(errs) != 0 {
		t.Fatalf("PutFile errors = %v", errs)
	}

	rc, err := stores.Open(context.Background(), "logs/test.log")
	if err != nil {
		t.Fatal(err)
	}
	defer rc.Close()
	got, err := io.ReadAll(rc)
	if err != nil {
		t.Fatal(err)
	}
	if string(got) != "hello world log content" {
		t.Fatalf("content = %q", got)
	}
}

func TestStoresRejectTraversal(t *testing.T) {
	stores, err := NewStores(spindleconfig.ArtifactStores{
		Disk: spindleconfig.ArtifactStoreDisk{Dir: t.TempDir()},
	}, "", "")
	if err != nil {
		t.Fatal(err)
	}

	source := filepath.Join(t.TempDir(), "source.log")
	if err := os.WriteFile(source, []byte("bad"), 0o644); err != nil {
		t.Fatal(err)
	}
	if errs := putErrs(stores.PutFile(context.Background(), "../outside", source)); len(errs) != 1 {
		t.Fatalf("PutFile errors = %v, want one", errs)
	}
	if _, err := stores.Open(context.Background(), "../outside"); err == nil {
		t.Fatal("Open with traversal ref succeeded")
	}
}

func TestStoresFanOutAndReadFallback(t *testing.T) {
	firstErr := errors.New("first store unavailable")
	first := &memoryStore{objects: make(map[string][]byte), putErr: firstErr, openErr: firstErr}
	second := &memoryStore{objects: make(map[string][]byte)}
	stores := &Stores{
		order:  []string{"first", "second"},
		stores: map[string]Store{"first": first, "second": second},
	}

	source := filepath.Join(t.TempDir(), "source.log")
	if err := os.WriteFile(source, []byte("fallback content"), 0o644); err != nil {
		t.Fatal(err)
	}
	errs := putErrs(stores.PutFile(context.Background(), "logs/test.log", source))
	if len(errs) != 1 || !errors.Is(errs[0], firstErr) {
		t.Fatalf("PutFile errors = %v", errs)
	}

	rc, err := stores.Open(context.Background(), "logs/test.log")
	if err != nil {
		t.Fatal(err)
	}
	defer rc.Close()
	got, err := io.ReadAll(rc)
	if err != nil {
		t.Fatal(err)
	}
	if string(got) != "fallback content" {
		t.Fatalf("content = %q", got)
	}
}
