package oauth

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/url"
	"slices"
	"strings"
	"sync"
	"time"

	comatproto "github.com/bluesky-social/indigo/api/atproto"
	indigooauth "github.com/bluesky-social/indigo/atproto/auth/oauth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/go-chi/chi/v5"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/migrator/config"
	"tangled.org/core/migrator/db"
	"tangled.org/core/netutil"
)

var (
	ErrGrantRequired           = errors.New("oauth grant required")
	ErrRepoExists              = errors.New("repository with this name already exists on the knot")
	ErrRepoNotFound            = errors.New("the knot has no such repository")
	ErrPrivateReposUnsupported = errors.New("the knot can't host private repositories")
)

const privateReposCapability = "knot-private-repos"

var baseScopes = []string{
	"atproto",
	"rpc:" + org_tangled.RepoCreateRepoNSID + "?aud=*",
	"rpc:" + org_tangled.RepoGetImportStatusNSID + "?aud=*",
	"repo:" + org_tangled.RepoDeclarationNSID + "?action=create",
}

type Client struct {
	app        *indigooauth.ClientApp
	store      *Store
	cfg        *config.Config
	http       *http.Client
	scopes     []string
	logger     *slog.Logger
	ownerLocks sync.Map
	sessions   sync.Map
}

func NewClient(cfg *config.Config, database *db.DB, directory identity.Directory, logger *slog.Logger) (*Client, error) {
	store := NewStore(database, cfg.ParsedMasterKey)
	clientID := strings.TrimSuffix(cfg.ServiceURL(), "/") + "/oauth-client-metadata.json"
	callback := strings.TrimSuffix(cfg.ServiceURL(), "/") + "/oauth/callback"
	aud := url.PathEscape(cfg.PocketServiceDid + pocketServiceFragment)
	scopes := append(slices.Clone(baseScopes),
		"rpc:"+pocketGetRecord+"?aud="+aud,
		"rpc:"+pocketPutRecord+"?aud="+aud,
	)
	oauthConfig := indigooauth.NewPublicConfig(clientID, callback, scopes)
	app := indigooauth.NewClientApp(&oauthConfig, store)
	app.Dir = directory
	if cfg.AllowPrivateNetworks {
		app.Client.Transport = netutil.SSRFTransport(true)
		app.Resolver.Client.Transport = netutil.SSRFTransport(true)
	}
	return &Client{
		app:    app,
		store:  store,
		cfg:    cfg,
		http:   &http.Client{Timeout: 30 * time.Second},
		scopes: scopes,
		logger: logger,
	}, nil
}

func (c *Client) Routes() http.Handler {
	r := chi.NewRouter()
	r.Get("/oauth-client-metadata.json", c.handleMetadata)
	r.Get("/oauth/start", c.handleStart)
	r.Get("/oauth/callback", c.handleCallback)
	return r
}

func (c *Client) HasSession(ctx context.Context, did string) bool {
	parsed, err := syntax.ParseDID(did)
	if err != nil {
		return false
	}
	session, err := c.store.GetSession(ctx, parsed, "")
	return err == nil && hasScopes(session.Scopes, c.scopes)
}

func hasScopes(granted, required []string) bool {
	for _, req := range required {
		if !slices.Contains(granted, req) {
			return false
		}
	}
	return true
}

func (c *Client) handleMetadata(w http.ResponseWriter, _ *http.Request) {
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	_ = json.NewEncoder(w).Encode(c.app.Config.ClientMetadata())
}

const (
	returnToCookie = "migrator_return_to"
	returnToMaxAge = 10 * 60
)

func setReturnToCookie(w http.ResponseWriter, value string, maxAge int) {
	http.SetCookie(w, &http.Cookie{
		Name:     returnToCookie,
		Value:    url.PathEscape(value),
		Path:     "/oauth",
		MaxAge:   maxAge,
		HttpOnly: true,
		Secure:   true,
		SameSite: http.SameSiteLaxMode, // the PDS bounces the browser back with a top-level GET
	})
}

func sanitizeReturnTo(raw string) (string, bool) {
	if raw == "" || len(raw) > 2048 {
		return "", false
	}
	if !strings.HasPrefix(raw, "/") || strings.HasPrefix(raw, "//") || strings.Contains(raw, "\\") {
		return "", false
	}
	if strings.IndexFunc(raw, func(r rune) bool { return r < ' ' || r == 0x7f }) >= 0 {
		return "", false
	}
	return raw, true
}

func (c *Client) returnTarget(w http.ResponseWriter, r *http.Request, errSignal string) string {
	path := config.DefaultReturnPath
	if cookie, err := r.Cookie(returnToCookie); err == nil {
		if value, err := url.PathUnescape(cookie.Value); err == nil {
			if safe, ok := sanitizeReturnTo(value); ok {
				path = safe
			}
		}
		setReturnToCookie(w, "", -1)
	}
	sep := "?"
	if strings.Contains(path, "?") {
		sep = "&"
	}
	if errSignal != "" {
		path += sep + "oauth_error=" + errSignal
	} else {
		path += sep + "migrator=granted"
	}
	return strings.TrimSuffix(c.cfg.AppURL, "/") + path
}

func (c *Client) handleStart(w http.ResponseWriter, r *http.Request) {
	did := r.URL.Query().Get("did")
	if _, err := syntax.ParseDID(did); err != nil {
		http.Error(w, "a valid did query parameter is required", http.StatusBadRequest)
		return
	}
	if safe, ok := sanitizeReturnTo(r.URL.Query().Get("return_to")); ok {
		setReturnToCookie(w, safe, returnToMaxAge)
	}
	redirect, err := c.app.StartAuthFlow(r.Context(), did)
	if err != nil {
		c.logger.Error("starting oauth grant", "did", did)
		http.Error(w, "could not start oauth grant", http.StatusBadGateway)
		return
	}
	http.Redirect(w, r, redirect, http.StatusFound)
}

func (c *Client) handleCallback(w http.ResponseWriter, r *http.Request) {
	sessData, err := c.app.ProcessCallback(r.Context(), r.URL.Query())
	errSignal := ""
	if err != nil {
		c.logger.Error("completing oauth grant", "err", err)
		errSignal = "grant_failed"
	} else if sessData != nil {
		// fresh grant rotates session id; evict cache so worker cannot replay revoked token
		c.sessions.Delete(sessData.AccountDID.String())
	}
	http.Redirect(w, r, c.returnTarget(w, r, errSignal), http.StatusSeeOther)
}

// serializes session access per owner because refresh tokens are single-use; concurrent refreshes kill the token family
func (c *Client) withOwnerSession(ctx context.Context, ownerDid string, fn func(*indigooauth.ClientSession) error) error {
	lock, _ := c.ownerLocks.LoadOrStore(ownerDid, new(sync.Mutex))
	mu := lock.(*sync.Mutex)
	mu.Lock()
	defer mu.Unlock()

	session, err := c.session(ctx, ownerDid)
	if err != nil {
		return err
	}
	if err := grantErr(fn(session)); err != nil {
		if errors.Is(err, ErrGrantRequired) {
			c.dropSession(ctx, ownerDid)
		}
		return err
	}
	return nil
}

// the auth server already revoked the token family, or the grant lacks a scope and a new one
// replaces it, so upstream revoke is omitted
func (c *Client) dropSession(ctx context.Context, ownerDid string) {
	c.sessions.Delete(ownerDid)
	did, err := syntax.ParseDID(ownerDid)
	if err != nil {
		return
	}
	if err := c.store.DeleteSession(ctx, did, ""); err != nil {
		c.logger.Error("deleting refused oauth session", "did", ownerDid, "err", err)
	}
}

// refresh happens lazily in DoWithAuth on 401; eager refresh would burn single-use tokens
func (c *Client) session(ctx context.Context, ownerDid string) (*indigooauth.ClientSession, error) {
	if cached, ok := c.sessions.Load(ownerDid); ok {
		current := cached.(*indigooauth.ClientSession)
		// avoids a lost eviction race reviving stale tokens
		if rowID, err := c.store.SessionID(ctx, ownerDid); err == nil && rowID == current.Data.SessionID {
			return current, nil
		}
		c.sessions.Delete(ownerDid)
	}
	did, err := syntax.ParseDID(ownerDid)
	if err != nil {
		return nil, err
	}
	sessionID, err := c.store.SessionID(ctx, ownerDid)
	if errors.Is(err, db.ErrNotFound) {
		return nil, ErrGrantRequired
	}
	if err != nil {
		return nil, err
	}
	session, err := c.app.ResumeSession(ctx, did, sessionID)
	if err != nil {
		return nil, fmt.Errorf("resuming oauth session: %w", err)
	}
	if !hasScopes(session.Data.Scopes, c.scopes) {
		return nil, ErrGrantRequired
	}
	c.sessions.Store(ownerDid, session)
	return session, nil
}

func (c *Client) UsableGrant(ctx context.Context, ownerDid string) error {
	return c.withOwnerSession(ctx, ownerDid, func(session *indigooauth.ClientSession) error {
		if _, err := comatproto.ServerGetServiceAuth(ctx, session.APIClient(), c.cfg.ServiceDid.String(), time.Now().Add(time.Minute).Unix(), org_tangled.RepoCreateRepoNSID); err != nil {
			return fmt.Errorf("minting user service token: %w", err)
		}
		return nil
	})
}

// invalid_grant is terminal because the auth server invalidates the entire token family, and a
// pds refusing a scope means the grant predates a scope the migrator now asks for
func grantErr(err error) error {
	if err == nil {
		return nil
	}
	if strings.Contains(err.Error(), "invalid_grant") || strings.Contains(err.Error(), "ScopeMissingError") {
		return fmt.Errorf("%w: %s", ErrGrantRequired, err)
	}
	return err
}

func (c *Client) userServiceToken(ctx context.Context, ownerDid, audience, lxm string) (string, error) {
	var token string
	err := c.withOwnerSession(ctx, ownerDid, func(session *indigooauth.ClientSession) error {
		var err error
		token, err = mintServiceToken(ctx, session, audience, lxm)
		return err
	})
	return token, err
}

func mintServiceToken(ctx context.Context, session *indigooauth.ClientSession, audience, lxm string) (string, error) {
	response, err := comatproto.ServerGetServiceAuth(ctx, session.APIClient(), audience, time.Now().Add(time.Minute).Unix(), lxm)
	if err != nil {
		return "", fmt.Errorf("minting user service token for %s: %w", lxm, err)
	}
	return response.Token, nil
}

const maxDescriptionRunes = 140

func (c *Client) CreateRepo(ctx context.Context, ownerDid, knotDid, name, description, sourceURL string, privateTarget bool) (string, error) {
	base, err := knotBase(knotDid)
	if err != nil {
		return "", err
	}
	// an older knot ignores the private flag and creates a public repo
	if privateTarget {
		if err := c.requirePrivateRepos(ctx, base); err != nil {
			return "", err
		}
	}
	token, err := c.userServiceToken(ctx, ownerDid, knotDid, org_tangled.RepoCreateRepoNSID)
	if err != nil {
		return "", err
	}
	input := &org_tangled.RepoCreateRepo_Input{Name: name}
	if privateTarget {
		input.Private = &privateTarget
	}
	if runes := []rune(strings.TrimSpace(description)); len(runes) > 0 {
		trimmed := string(runes[:min(len(runes), maxDescriptionRunes)])
		input.Description = &trimmed
	}
	input.Source = &org_tangled.RepoCreateRepo_Input_Source{
		RepoDefs_SourceExternal: &org_tangled.RepoDefs_SourceExternal{Uri: sourceURL},
	}
	body, err := json.Marshal(input)
	if err != nil {
		return "", err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, base+"/xrpc/"+org_tangled.RepoCreateRepoNSID, bytes.NewReader(body))
	if err != nil {
		return "", err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Authorization", "Bearer "+token)
	resp, err := c.doKnotRequest(req, privateTarget)
	if err != nil {
		return "", fmt.Errorf("calling knot createRepo: %w", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode == http.StatusConflict {
		return "", fmt.Errorf("%w: %s", ErrRepoExists, responseError("knot createRepo", resp))
	}
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return "", responseError("knot createRepo", resp)
	}
	var out org_tangled.RepoCreateRepo_Output
	if err := json.NewDecoder(io.LimitReader(resp.Body, 1<<20)).Decode(&out); err != nil {
		return "", fmt.Errorf("decoding knot createRepo response: %w", err)
	}
	if out.Did == nil || *out.Did == "" {
		return "", errors.New("knot createRepo response omitted did")
	}
	return *out.Did, nil
}

func (c *Client) requirePrivateRepos(ctx context.Context, base string) error {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, base+"/xrpc/"+org_tangled.KnotDescribeKnotNSID, nil)
	if err != nil {
		return err
	}
	resp, err := c.doWithoutRedirect(req)
	if err != nil {
		return fmt.Errorf("calling knot describeKnot: %w", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode == http.StatusNotFound {
		return fmt.Errorf("%w: it has no describeKnot", ErrPrivateReposUnsupported)
	}
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return responseError("knot describeKnot", resp)
	}
	var out org_tangled.KnotDescribeKnot_Output
	if err := json.NewDecoder(io.LimitReader(resp.Body, 64<<10)).Decode(&out); err != nil {
		return fmt.Errorf("decoding knot describeKnot response: %w", err)
	}
	if !slices.Contains(out.Capabilities, privateReposCapability) {
		return ErrPrivateReposUnsupported
	}
	return nil
}

const (
	ImportFetching = "fetching"
	ImportPresent  = "present"
	ImportPartial  = "partial"
	ImportFailed   = "failed"
)

func (c *Client) ImportStatus(ctx context.Context, ownerDid, knotDid, repoDid string, privateTarget bool) (string, error) {
	base, err := knotBase(knotDid)
	if err != nil {
		return "", err
	}
	query := url.Values{}
	query.Set("repo", repoDid)
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, base+"/xrpc/"+org_tangled.RepoGetImportStatusNSID+"?"+query.Encode(), nil)
	if err != nil {
		return "", err
	}
	if privateTarget {
		token, err := c.userServiceToken(ctx, ownerDid, knotDid+"#tangled_knot", org_tangled.RepoGetImportStatusNSID)
		if err != nil {
			return "", err
		}
		req.Header.Set("Authorization", "Bearer "+token)
	}
	resp, err := c.doKnotRequest(req, privateTarget)
	if err != nil {
		return "", fmt.Errorf("calling knot getImportStatus: %w", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode == http.StatusNotFound {
		return "", fmt.Errorf("%w: %s", ErrRepoNotFound, responseError("knot getImportStatus", resp))
	}
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return "", responseError("knot getImportStatus", resp)
	}
	var out org_tangled.RepoGetImportStatus_Output
	if err := json.NewDecoder(io.LimitReader(resp.Body, 64<<10)).Decode(&out); err != nil {
		return "", fmt.Errorf("decoding knot getImportStatus response: %w", err)
	}
	if out.Status == nil {
		return "", nil
	}
	return *out.Status, nil
}

// the declaration is what makes the knot's repo show up under the owner, so it goes last
func (c *Client) PutRepoRecord(ctx context.Context, ownerDid, name, repoDid string, privateTarget bool) error {
	rkey := strings.ToLower(strings.TrimSpace(name))
	record := &org_tangled.RepoDeclaration{
		LexiconTypeID: org_tangled.RepoDeclarationNSID,
		CreatedAt:     time.Now().UTC().Format(time.RFC3339),
		Repo:          repoDid,
	}
	did, err := syntax.ParseDID(ownerDid)
	if err != nil {
		return fmt.Errorf("parsing owner did: %w", err)
	}
	return c.withOwnerSession(ctx, ownerDid, func(session *indigooauth.ClientSession) error {
		if privateTarget {
			return c.putPocketRepoRecord(ctx, session, rkey, record)
		}
		return c.putRepoRecord(ctx, session, did, rkey, record)
	})
}

func (c *Client) putRepoRecord(ctx context.Context, session *indigooauth.ClientSession, did syntax.DID, rkey string, record *org_tangled.RepoDeclaration) error {
	ownerDid := did.String()
	doc, err := c.app.Dir.LookupDID(ctx, did)
	if err != nil {
		return fmt.Errorf("resolving owner did %q: %w", ownerDid, err)
	}
	pds := doc.PDSEndpoint()
	if pds == "" {
		return fmt.Errorf("owner did %q publishes no pds", ownerDid)
	}

	if existing, found := c.existingRepoRecord(ctx, session, pds, ownerDid, rkey); found {
		if existing != record.Repo {
			return fmt.Errorf("a declaration for %q already names repository %s", rkey, existing)
		}
		c.logger.Info("repo declaration was already written by an earlier attempt", "rkey", rkey, "repoDid", record.Repo)
		return nil
	}
	return c.writeRecord(ctx, session, pds, "com.atproto.repo.createRecord", map[string]any{
		"repo":       ownerDid,
		"collection": org_tangled.RepoDeclarationNSID,
		"rkey":       rkey,
		"record":     record,
	})
}

func (c *Client) writeRecord(ctx context.Context, session *indigooauth.ClientSession, pds, nsid string, input map[string]any) error {
	body, err := json.Marshal(input)
	if err != nil {
		return err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost,
		strings.TrimSuffix(pds, "/")+"/xrpc/"+nsid, bytes.NewReader(body))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")

	lxm, err := syntax.ParseNSID(nsid)
	if err != nil {
		return err
	}
	resp, err := session.DoWithAuth(c.http, req, lxm)
	if err != nil {
		return fmt.Errorf("writing repo record: %w", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return responseError("repo record write", resp)
	}
	return nil
}

func (c *Client) existingRepoRecord(ctx context.Context, session *indigooauth.ClientSession, pds, ownerDid, rkey string) (string, bool) {
	query := url.Values{}
	query.Set("repo", ownerDid)
	query.Set("collection", org_tangled.RepoDeclarationNSID)
	query.Set("rkey", rkey)
	req, err := http.NewRequestWithContext(ctx, http.MethodGet,
		strings.TrimSuffix(pds, "/")+"/xrpc/com.atproto.repo.getRecord?"+query.Encode(), nil)
	if err != nil {
		return "", false
	}
	lxm, err := syntax.ParseNSID("com.atproto.repo.getRecord")
	if err != nil {
		return "", false
	}
	resp, err := session.DoWithAuth(c.http, req, lxm)
	if err != nil {
		return "", false
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return "", false
	}
	var out struct {
		Value struct {
			Repo string `json:"repo"`
		} `json:"value"`
	}
	if err := json.NewDecoder(io.LimitReader(resp.Body, 64<<10)).Decode(&out); err != nil {
		return "", false
	}
	return out.Value.Repo, true
}

func (c *Client) doKnotRequest(req *http.Request, privateTarget bool) (*http.Response, error) {
	if privateTarget {
		return c.doWithoutRedirect(req)
	}
	return c.http.Do(req)
}

func (c *Client) doWithoutRedirect(req *http.Request) (*http.Response, error) {
	client := *c.http
	client.CheckRedirect = func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }
	return client.Do(req)
}

func knotBase(did string) (string, error) {
	if !strings.HasPrefix(did, "did:web:") {
		return "", fmt.Errorf("knot DID must be did:web: %q", did)
	}
	parts := strings.Split(strings.TrimPrefix(did, "did:web:"), ":")
	host, err := url.PathUnescape(parts[0])
	if err != nil || host == "" {
		return "", fmt.Errorf("invalid knot DID %q", did)
	}
	base := "https://" + host
	if len(parts) > 1 {
		base += "/" + strings.Join(parts[1:], "/")
	}
	return strings.TrimSuffix(base, "/"), nil
}

func responseError(operation string, resp *http.Response) error {
	body, _ := io.ReadAll(io.LimitReader(resp.Body, 64<<10))
	return fmt.Errorf("%s returned HTTP %d: %s", operation, resp.StatusCode, strings.TrimSpace(string(body)))
}
