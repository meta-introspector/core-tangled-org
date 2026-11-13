package sites

import (
	"context"
	"errors"
	"fmt"
	"net"
	"net/http"
	"path"
	"strings"
	"time"

	"tangled.org/core/gitclient"
	"tangled.org/core/sitesd/cloudflare"
	"tangled.org/core/sitesd/config"
	"tangled.org/core/sitesd/models"
	"tangled.org/core/spindle/netguard"
)

func prefix(repoDid, rkey string) string {
	return repoDid + "/" + rkey + "/"
}

// cap on one fetch's pack, which is normally the whole deploy directory
const maxPackBytes = 256 << 20

// a repo's knot comes from records its owner controls. outside dev the fetch refuses internal addresses
var knotHTTP = &http.Client{Transport: &http.Transport{
	DialContext: (&net.Dialer{Timeout: 10 * time.Second, Control: netguard.RefuseSpecialPurposeAddrs}).DialContext,
}}

func Deploy(
	ctx context.Context,
	cf *cloudflare.Client,
	config *config.Config,
	f *models.Repo,
	branch string,
	deployDir string,
) error {
	client := http.DefaultClient
	if !config.Core.Dev {
		client = knotHTTP
	}
	// plain http to a dev knot only reaches caddy's redirect, so always ask over https
	git := gitclient.New(client, "https://"+f.Knot+"/"+f.RepoDid, maxPackBytes)
	commit, err := git.Resolve(ctx, branch)
	if errors.Is(err, gitclient.ErrRefNotFound) {
		return fmt.Errorf("branch %q does not exist", branch)
	}
	if err != nil {
		return fmt.Errorf("resolving branch %q: %w", branch, err)
	}
	files, err := readDeployDir(ctx, git, commit, deployDir)
	if err != nil {
		return err
	}

	if err := cf.SyncFiles(ctx, prefix(f.Did, f.Rkey), files); err != nil {
		return fmt.Errorf("syncing files to R2: %w", err)
	}

	return nil
}

// regular files under deployDir by relative path; symlinks and submodules are
// never uploaded. error text goes to the user's deploy history
func readDeployDir(ctx context.Context, git *gitclient.Client, commit gitclient.Oid, deployDir string) (map[string][]byte, error) {
	dir := path.Clean("./" + deployDir)
	if dir == ".." || strings.HasPrefix(dir, "../") {
		return nil, fmt.Errorf("deploy directory %q escapes the repo", deployDir)
	}
	if dir == "." {
		dir = ""
	}
	entries, err := git.ReadTree(ctx, commit, dir)
	switch {
	case errors.Is(err, gitclient.ErrNotDir):
		return nil, fmt.Errorf("deploy directory %q is not a directory", deployDir)
	case errors.Is(err, gitclient.ErrPathNotFound):
		return nil, fmt.Errorf("deploy directory %q does not exist", deployDir)
	case err != nil:
		return nil, fmt.Errorf("reading deploy directory %q: %w", deployDir, err)
	}
	files := make(map[string][]byte)
	for _, e := range entries {
		if strings.HasPrefix(e.Mode, "100") {
			files[e.Name] = e.Data
		}
	}
	if len(files) == 0 {
		return nil, fmt.Errorf("deploy directory %q contains no files", deployDir)
	}
	return files, nil
}
