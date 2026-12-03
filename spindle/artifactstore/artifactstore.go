package artifactstore

import (
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"

	"github.com/aws/aws-sdk-go-v2/config"
	"github.com/aws/aws-sdk-go-v2/service/s3"
	spindleconfig "tangled.org/core/spindle/config"
	"tangled.org/core/spindle/storage"
)

type Writer interface {
	Put(ctx context.Context, ref string, r io.Reader) error
}

type Reader interface {
	Open(ctx context.Context, ref string) (io.ReadCloser, error)
}

// missing refs are not errors
type Store interface {
	Writer
	Reader
	Delete(ctx context.Context, ref string) error
}

type storageStore struct {
	storage.Storage
}

func (s storageStore) Open(ctx context.Context, ref string) (io.ReadCloser, error) {
	return s.Get(ctx, ref)
}

type diskStore struct {
	storageStore
	root string
}

func newDiskStore(root string) (*diskStore, error) {
	backend, err := storage.NewPrivateDisk(root)
	if err != nil {
		return nil, err
	}
	return &diskStore{
		storageStore: storageStore{Storage: backend},
		root:         filepath.Clean(root),
	}, nil
}

func (s *diskStore) target(ref string) (string, error) {
	if err := storage.ValidateKey(ref); err != nil {
		return "", err
	}
	return filepath.Join(s.root, filepath.FromSlash(ref)), nil
}

type Stores struct {
	order  []string
	stores map[string]Store
}

func NewStores(cfg spindleconfig.ArtifactStores, diskFallback, legacyS3Bucket string) (*Stores, error) {
	stores := &Stores{stores: make(map[string]Store)}
	diskDir := cfg.Disk.Dir
	if diskDir == "" {
		diskDir = diskFallback
	}
	if diskDir != "" {
		disk, err := newDiskStore(diskDir)
		if err != nil {
			return nil, err
		}
		stores.order = append(stores.order, "disk")
		stores.stores["disk"] = disk
	}

	bucket := cfg.S3.Bucket
	if bucket == "" {
		bucket = legacyS3Bucket
	}
	if bucket != "" {
		awsCfg, err := config.LoadDefaultConfig(context.Background(), config.WithRegion(cfg.S3.Region))
		if err != nil {
			return nil, fmt.Errorf("load aws config: %w", err)
		}
		backend, err := storage.NewS3(s3.NewFromConfig(awsCfg), bucket, "")
		if err != nil {
			return nil, err
		}
		stores.order = append(stores.order, "s3")
		stores.stores["s3"] = storageStore{Storage: backend}
	}
	return stores, nil
}

func (s *Stores) Names() []string {
	return append([]string(nil), s.order...)
}

func (s *Stores) Store(name string) (Store, bool) {
	store, ok := s.stores[name]
	return store, ok
}

func (s *Stores) Open(ctx context.Context, ref string) (io.ReadCloser, error) {
	var errs []error
	for _, name := range s.order {
		rc, err := s.stores[name].Open(ctx, ref)
		if err == nil {
			return rc, nil
		}
		errs = append(errs, fmt.Errorf("%s: %w", name, err))
	}
	return nil, fmt.Errorf("open artifact %q: %w", ref, errors.Join(errs...))
}

// a store with InPlace set holds the source file itself, so deleting it deletes the archive
type PutResult struct {
	InPlace bool
	Err     error
}

func (s *Stores) PutFile(ctx context.Context, ref, sourcePath string) []PutResult {
	results := make([]PutResult, 0, len(s.order))
	for _, name := range s.order {
		store := s.stores[name]
		inPlace, err := targetIsSource(store, ref, sourcePath)
		if err == nil && !inPlace {
			err = putFile(ctx, store, ref, sourcePath)
		}
		if err != nil {
			err = fmt.Errorf("%s: %w", name, err)
		}
		results = append(results, PutResult{InPlace: inPlace, Err: err})
	}
	return results
}

// compares by inode, so symlinks and relative dirs count
func targetIsSource(store Store, ref, sourcePath string) (bool, error) {
	disk, ok := store.(*diskStore)
	if !ok {
		return false, nil
	}
	target, err := disk.target(ref)
	if err != nil {
		return false, err
	}
	source, err := os.Stat(sourcePath)
	if err != nil {
		return false, fmt.Errorf("open source: %w", err)
	}
	existing, err := os.Stat(target)
	if errors.Is(err, os.ErrNotExist) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	return os.SameFile(source, existing), nil
}

func putFile(ctx context.Context, store Store, ref, sourcePath string) error {
	file, err := os.Open(sourcePath)
	if err != nil {
		return fmt.Errorf("open source: %w", err)
	}
	defer file.Close()
	return store.Put(ctx, ref, file)
}

func (s *Stores) Delete(ctx context.Context, ref string) []error {
	var errs []error
	for _, name := range s.order {
		if err := s.stores[name].Delete(ctx, ref); err != nil {
			errs = append(errs, fmt.Errorf("%s: %w", name, err))
		}
	}
	return errs
}
