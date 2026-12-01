package xrpc

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/url"
	"strings"
	"time"

	db "tangled.org/core/deliberi/db"
	"tangled.org/core/hostutil"
)

const (
	repoStatusTimeout = 5 * time.Second
	repoStatusMaxBody = 4 << 10
)

// the client for pds urls taken from did documents: refuses non-public
// addresses and redirects unless dev
func NewPdsProbe(dev bool) *http.Client {
	return hostutil.SafeClient(dev, repoStatusTimeout)
}

// frees addr when its owner is definitively deleted on its pds. an account that
// never wrote a tracked record never reaches the ingester, so nothing else
// would ever release its emails
func (x *Xrpc) reclaimDeletedOwner(ctx context.Context, l *slog.Logger, addr string) (bool, error) {
	owner, err := db.GetDidForEmail(x.DB, addr)
	if errors.Is(err, sql.ErrNoRows) {
		return true, nil
	}
	if err != nil {
		return false, fmt.Errorf("looking up owner of %s: %w", addr, err)
	}
	deleted, err := x.AccountDeleted(ctx, owner)
	if err != nil {
		l.Info("owner of email not confirmed deleted", "old_did", owner, "err", err)
		return false, nil
	}
	if !deleted {
		return false, nil
	}

	tx, err := x.DB.BeginTx(ctx, nil)
	if err != nil {
		return false, fmt.Errorf("starting reclaim tx: %w", err)
	}
	defer tx.Rollback()
	emails, err := db.DeleteAccountEmails(tx, owner)
	if err != nil {
		return false, fmt.Errorf("deleting emails of %s: %w", owner, err)
	}
	if err := tx.Commit(); err != nil {
		return false, err
	}
	l.Info("reclaimed emails of deleted account", "old_did", owner, "count", len(emails))

	if x.KV != nil {
		for _, email := range emails {
			x.KV.DeleteEmailKey(email)
		}
		x.KV.DeletePrimaryEmail(owner)
	}
	return true, nil
}

// true only when the did's current pds reports the account deleted: a 200 with
// active=false, status=deleted, or the pds no longer knowing the repo. every
// other outcome is an error or false, since deactivated, takendown and suspended
// accounts can come back
func (x *Xrpc) AccountDeleted(ctx context.Context, did string) (bool, error) {
	if x.IdResolver == nil || x.PdsProbe == nil {
		return false, errors.New("repo status check not configured")
	}
	ctx, cancel := context.WithTimeout(ctx, repoStatusTimeout)
	defer cancel()

	// a cached did document may name a pds the account has since left
	if err := x.IdResolver.InvalidateIdent(ctx, did); err != nil {
		return false, fmt.Errorf("purging did document: %w", err)
	}
	ident, err := x.IdResolver.ResolveAtIdentifier(ctx, did)
	if err != nil {
		return false, fmt.Errorf("resolving did: %w", err)
	}
	pds := ident.PDSEndpoint()
	if pds == "" {
		return false, errors.New("did document has no pds")
	}
	if err := hostutil.ValidateExternalURL(pds, x.Config.Dev); err != nil {
		return false, fmt.Errorf("pds url %q: %w", pds, err)
	}

	endpoint := strings.TrimSuffix(pds, "/") + "/xrpc/com.atproto.sync.getRepoStatus?did=" + url.QueryEscape(did)
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, endpoint, nil)
	if err != nil {
		return false, err
	}
	resp, err := x.PdsProbe.Do(req)
	if err != nil {
		return false, fmt.Errorf("fetching repo status: %w", err)
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(io.LimitReader(resp.Body, repoStatusMaxBody))
	if err != nil {
		return false, fmt.Errorf("reading repo status: %w", err)
	}

	switch resp.StatusCode {
	case http.StatusOK:
		var st struct {
			Did    string `json:"did"`
			Active *bool  `json:"active"`
			Status string `json:"status"`
		}
		if err := json.Unmarshal(body, &st); err != nil {
			return false, fmt.Errorf("decoding repo status: %w", err)
		}
		return st.Did == did && st.Active != nil && !*st.Active && st.Status == "deleted", nil
	case http.StatusBadRequest:
		var e struct {
			Error string `json:"error"`
		}
		if err := json.Unmarshal(body, &e); err != nil {
			return false, fmt.Errorf("decoding repo status error: %w", err)
		}
		return e.Error == "RepoNotFound" || e.Error == "AccountNotFound", nil
	default:
		return false, fmt.Errorf("repo status returned %d", resp.StatusCode)
	}
}
