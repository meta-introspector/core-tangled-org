package sites

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path"
	"path/filepath"
	"strings"

	lexutil "github.com/bluesky-social/indigo/lex/util"
	indigoxrpc "github.com/bluesky-social/indigo/xrpc"
	"tangled.org/core/appview/models"
	"tangled.org/core/sitesd/cloudflare"
	"tangled.org/core/sitesd/config"
)

func prefix(repoDid, rkey string) string {
	return repoDid + "/" + rkey + "/"
}

func Deploy(
	ctx context.Context,
	cf *cloudflare.Client,
	config *config.Config,
	f *models.Repo,
	branch string,
	deployDir string,
) error {
	tmpDir, err := os.MkdirTemp("", "tangled-sites-*")
	if err != nil {
		return fmt.Errorf("creating temp dir: %w", err)
	}
	defer os.RemoveAll(tmpDir)

	if err := extractArchive(ctx, f, branch, tmpDir); err != nil {
		return fmt.Errorf("extracting archive: %w", err)
	}

	deployRoot := filepath.Join(tmpDir, filepath.FromSlash(deployDir))
	rel, err := filepath.Rel(tmpDir, deployRoot)
	if err != nil || rel == ".." || strings.HasPrefix(rel, ".."+string(os.PathSeparator)) {
		return fmt.Errorf("deploy directory %q escapes the archive", deployDir)
	}
	files, err := collectFiles(deployRoot, deployDir)
	if err != nil {
		return err
	}

	if err := cf.SyncFiles(ctx, prefix(f.Did, f.Rkey), files); err != nil {
		return fmt.Errorf("syncing files to R2: %w", err)
	}

	return nil
}

// error text goes to the user's deploy history, so it names deployDir and never the temp deployRoot
func collectFiles(deployRoot, deployDir string) (map[string][]byte, error) {
	root, err := os.Stat(deployRoot)
	if errors.Is(err, fs.ErrNotExist) {
		return nil, fmt.Errorf("deploy directory %q does not exist", deployDir)
	}
	if err != nil {
		return nil, fmt.Errorf("opening deploy directory %q: %w", deployDir, withoutPath(err))
	}
	if !root.IsDir() {
		return nil, fmt.Errorf("deploy directory %q is not a directory", deployDir)
	}

	files := make(map[string][]byte)
	err = filepath.WalkDir(deployRoot, func(p string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() {
			return nil
		}
		rel, err := filepath.Rel(deployRoot, p)
		if err != nil {
			return err
		}
		rel = filepath.ToSlash(rel)
		if !d.Type().IsRegular() {
			return fmt.Errorf("deploy entry %q is not a regular file", path.Join(deployDir, rel))
		}
		content, err := os.ReadFile(p)
		if err != nil {
			return err
		}
		files[rel] = content
		return nil
	})
	if err != nil {
		return nil, withoutPath(err)
	}
	if len(files) == 0 {
		return nil, fmt.Errorf("deploy directory %q contains no files", deployDir)
	}
	return files, nil
}

func withoutPath(err error) error {
	var pathErr *fs.PathError
	if errors.As(err, &pathErr) {
		return fmt.Errorf("%s: %w", pathErr.Op, pathErr.Err)
	}
	return err
}

const archiveNSID = "org.tangled.git.getArchive"

// the archive prefix is stripped again on extract, so its name doesn't matter
const archivePrefix = "site/"

func extractArchive(ctx context.Context, f *models.Repo, branch, destDir string) error {
	// plain http to a dev knot only reaches caddy's redirect, so always ask over https
	xrpcc := &indigoxrpc.Client{Host: "https://" + f.Knot}
	params := map[string]any{
		"repo":   f.RepoDid,
		"ref":    branch,
		"format": "tar.gz",
		"prefix": archivePrefix,
	}
	var data bytes.Buffer
	if err := xrpcc.LexDo(ctx, lexutil.Query, "", archiveNSID, params, nil, &data); err != nil {
		return fmt.Errorf("fetching archive: %w", err)
	}

	return extractTarGz(&data, destDir)
}

// strip git archive prefix, rejecting paths outside the destination
func extractTarGz(r io.Reader, destDir string) error {
	gz, err := gzip.NewReader(r)
	if err != nil {
		return fmt.Errorf("opening gzip stream: %w", err)
	}
	defer gz.Close()

	root := filepath.Clean(destDir) + string(os.PathSeparator)
	tr := tar.NewReader(gz)
	for {
		hdr, err := tr.Next()
		if err == io.EOF {
			return nil
		}
		if err != nil {
			return fmt.Errorf("reading tar: %w", err)
		}

		name := hdr.Name
		i := strings.Index(name, "/")
		if i < 0 {
			continue
		}
		name = name[i+1:]
		if name == "" {
			continue
		}

		target := filepath.Join(destDir, filepath.FromSlash(name))
		if !strings.HasPrefix(target, root) {
			continue
		}

		switch hdr.Typeflag {
		case tar.TypeDir:
			if err := os.MkdirAll(target, 0o755); err != nil {
				return err
			}
		case tar.TypeReg:
			if err := os.MkdirAll(filepath.Dir(target), 0o755); err != nil {
				return err
			}
			out, err := os.OpenFile(target, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, hdr.FileInfo().Mode())
			if err != nil {
				return err
			}
			if _, err := io.Copy(out, tr); err != nil {
				out.Close()
				return err
			}
			out.Close()
		case tar.TypeSymlink:
			// never read archive symlink targets into r2
			continue
		default:
			return fmt.Errorf("unsupported archive entry: name %q type %d", hdr.Name, hdr.Typeflag)
		}
	}
}
