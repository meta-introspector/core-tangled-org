package spindle

import (
	"context"
	"errors"
	"fmt"
	pathpkg "path"
	"strings"

	"github.com/bluesky-social/indigo/atproto/syntax"

	"tangled.org/core/gitutil"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/workflow"
)

// no fetch here, it uses a clone that already has the commit or asks the knot
func (s *Spindle) readWorkflowDir(ctx context.Context, repoDid syntax.DID, ref string) (workflow.RawPipeline, string, error) {
	repo, err := s.db.GetRepoByDid(repoDid)
	if err != nil {
		return nil, "", fmt.Errorf("unknown repoDid %s: %w", repoDid, err)
	}
	k := knotclient.Knot{Host: repo.Knot}

	admitted := false
	admit := func() error {
		if admitted {
			return nil
		}
		admitted = true
		return s.workflowDefs.admit(repoDid)
	}

	commit := ref
	if !gitutil.Rev(ref).IsObjectID() {
		if err := admit(); err != nil {
			return nil, "", err
		}
		if commit, err = s.resolveWorkflowRef(ctx, *repo, ref); err != nil {
			return nil, "", err
		}
	}

	raw, ok, err := s.readLocalWorkflows(ctx, s.newRepoPath(repoDid), commit)
	if ok || err != nil {
		return raw, commit, err
	}
	if err := admit(); err != nil {
		return nil, "", err
	}
	raw, err = s.readKnotWorkflows(ctx, k, repoDid, commit)
	return raw, commit, err
}

func (s *Spindle) resolveWorkflowRef(ctx context.Context, repo db.Repo, ref string) (string, error) {
	if ref == "HEAD" {
		_, hash, err := s.getRepoDefaultBranch(ctx, repo)
		return hash, err
	}
	k := knotclient.Knot{Host: repo.Knot}
	var hash string
	var err error
	switch tag, isTag := strings.CutPrefix(ref, "refs/tags/"); {
	case isTag:
		hash, err = s.knots.GetTag(ctx, k, repo.RepoDid, tag)
	case strings.HasPrefix(ref, "refs/heads/"):
		hash, err = s.knots.GetBranch(ctx, k, repo.RepoDid, strings.TrimPrefix(ref, "refs/heads/"))
	default:
		// a bare name checks branches before tags, like git does
		if hash, err = s.knots.GetBranch(ctx, k, repo.RepoDid, ref); errors.Is(err, knotclient.ErrRefNotFound) {
			hash, err = s.knots.GetTag(ctx, k, repo.RepoDid, ref)
		}
	}
	if err != nil {
		return "", fmt.Errorf("resolving %s of %s: %w", ref, repo.RepoDid, err)
	}
	if hash == "" {
		return "", fmt.Errorf("%s of %s has no commit hash", ref, repo.RepoDid)
	}
	return hash, nil
}

// no lock, a fetch replacing the clone only makes git fail, which falls back to the knot
func (s *Spindle) readLocalWorkflows(ctx context.Context, repoPath, commit string) (raw workflow.RawPipeline, ok bool, err error) {
	if _, err := gitutil.OutputOffline(ctx, "-C", repoPath, "cat-file", "-e", commit+"^{commit}"); err != nil {
		return nil, false, nil
	}
	raw, err = readWorkflowTree(ctx, gitutil.OutputOffline, repoPath, commit)
	if errors.Is(err, errTooManyWorkflowFiles) {
		return nil, true, err
	}
	return raw, err == nil, nil
}

func (s *Spindle) readKnotWorkflows(ctx context.Context, k knotclient.Knot, repoDid syntax.DID, commit string) (workflow.RawPipeline, error) {
	entries, err := s.knots.GetTree(ctx, k, repoDid, commit, workflow.WorkflowDir)
	if errors.Is(err, knotclient.ErrPathNotFound) {
		return nil, nil
	}
	if err != nil {
		return nil, fmt.Errorf("listing %s: %w", workflow.WorkflowDir, err)
	}
	var raw workflow.RawPipeline
	for _, entry := range entries {
		if !isRegularFileMode(entry.Mode) {
			continue
		}
		if len(raw) >= maxWorkflowFiles {
			return nil, fmt.Errorf("%w: more than %d files under %s", errTooManyWorkflowFiles, maxWorkflowFiles, workflow.WorkflowDir)
		}
		contents, err := s.knots.GetBlob(ctx, k, repoDid, commit, workflow.WorkflowDir+"/"+entry.Name)
		if err != nil {
			return nil, fmt.Errorf("reading raw content of '%s': %w", entry.Name, err)
		}
		raw = append(raw, workflow.RawWorkflow{Name: entry.Name, Contents: contents})
	}
	return raw, nil
}

// the knot pads modes to seven digits, git prints six
func isRegularFileMode(mode string) bool {
	mode = strings.TrimLeft(mode, "0")
	return mode == "100644" || mode == "100755"
}

type gitOutput func(ctx context.Context, args ...string) ([]byte, error)

// a symlink in .tangled could point reads at files on this host
func readWorkflowTree(ctx context.Context, git gitOutput, repoPath, commit string) (workflow.RawPipeline, error) {
	listing, err := git(ctx, "-C", repoPath, "ls-tree", "-z", commit, workflow.WorkflowDir+"/")
	if err != nil {
		return nil, fmt.Errorf("listing %s: %w", workflow.WorkflowDir, err)
	}
	var raw workflow.RawPipeline
	for _, entry := range strings.Split(string(listing), "\x00") {
		meta, path, ok := strings.Cut(entry, "\t")
		fields := strings.Fields(meta)
		if !ok || len(fields) != 3 || !isRegularFileMode(fields[0]) {
			continue
		}
		if len(raw) >= maxWorkflowFiles {
			return nil, fmt.Errorf("%w: more than %d files under %s", errTooManyWorkflowFiles, maxWorkflowFiles, workflow.WorkflowDir)
		}
		contents, err := git(ctx, "-C", repoPath, "cat-file", "blob", fields[2])
		if err != nil {
			return nil, fmt.Errorf("reading raw content of '%s': %w", path, err)
		}
		raw = append(raw, workflow.RawWorkflow{Name: pathpkg.Base(path), Contents: contents})
	}
	return raw, nil
}
