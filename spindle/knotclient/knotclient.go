package knotclient

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"path"
	"strings"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	lru "github.com/hashicorp/golang-lru/v2"
	"github.com/hashicorp/golang-lru/v2/expirable"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/gitclient"
	"tangled.org/core/gitutil"
	"tangled.org/core/repoident"
	"tangled.org/core/spindle/netguard"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	ManifestRkey    = "self"
	RefsRkey        = "self"
	pageSize        = 100
	maxListPages    = 32
	maxErrorBody    = 4096
	maxResponseBody = 4 << 20
	timeout         = 30 * time.Second
	tlsTimeout      = 10 * time.Second
	// per-repo cooldown before KnotOfFresh purges the cache again
	refreshCooldown = time.Minute
	refreshTracked  = 10_000

	uploadPackNSID = syntax.NSID("org.tangled.git.uploadPack")
)

var (
	ErrTooManyRecords = errors.New("more records than spindle pages through")
	ErrNotFound       = errors.New("record not found on the knot")
	ErrDenied         = errors.New("record access refused by knot")
	ErrNoKnot         = errors.New("repo did document names no knot")
)

type Knot struct {
	Did  syntax.DID // the knot's did:web
	Host string     // host[:port], the form spindle's repos table keeps in Knot
	// empty when only a host is known, then base picks one from dev and the host
	Scheme string
}

// its own type so a knot read can't be pointed at a pds
type Pds struct {
	Host   string
	Scheme string
}

func PdsAt(endpoint string) (Pds, bool) {
	u, err := url.Parse(endpoint)
	if err != nil || u.Host == "" || (u.Scheme != "https" && u.Scheme != "http") {
		return Pds{}, false
	}
	return Pds{Host: u.Host, Scheme: u.Scheme}, true
}

func (p Pds) base() string {
	return p.Scheme + "://" + p.Host
}

type Client struct {
	dir           identity.Directory
	http          *http.Client
	dev           bool
	refreshed     *expirable.LRU[syntax.DID, struct{}]
	refreshMu     sync.Mutex
	signer        *serviceauth.Signer
	collaborators *lru.Cache[collaboratorKey, repoFact[bool]]
	owners        *lru.Cache[repoFactKey, repoFact[syntax.DID]]
	rosters       *lru.Cache[repoFactKey, repoFact[[]string]]
}

// a did doc can point at any host, internal ones included, so refuse special addresses unless dev
func Dialer(dev bool) *net.Dialer {
	dialer := &net.Dialer{Timeout: timeout}
	if !dev {
		dialer.Control = netguard.RefuseSpecialPurposeAddrs
	}
	return dialer
}

func HTTPClient(dev bool) *http.Client {
	return &http.Client{
		Timeout:   timeout,
		Transport: &http.Transport{DialContext: Dialer(dev).DialContext, TLSHandshakeTimeout: tlsTimeout},
		// go keeps Authorization on same host redirects, even https to http
		CheckRedirect: func(req *http.Request, via []*http.Request) error {
			req.Header.Del("Authorization")
			if len(via) >= 10 {
				return errors.New("stopped after 10 redirects")
			}
			return nil
		},
	}
}

func New(dir identity.Directory, httpClient *http.Client, dev bool) *Client {
	collaborators, _ := lru.New[collaboratorKey, repoFact[bool]](4096)
	owners, _ := lru.New[repoFactKey, repoFact[syntax.DID]](4096)
	rosters, _ := lru.New[repoFactKey, repoFact[[]string]](64)
	return &Client{
		dir: dir, http: httpClient, dev: dev, collaborators: collaborators, owners: owners, rosters: rosters,
		refreshed: expirable.NewLRU[syntax.DID, struct{}](refreshTracked, nil, refreshCooldown),
	}
}

// KnotOfFresh drops a repo's cached doc once per cooldown when another knot notifies
func (c *Client) KnotOfFresh(ctx context.Context, repo syntax.DID) (Knot, error) {
	c.refreshMu.Lock()
	refresh := !c.refreshed.Contains(repo)
	if refresh {
		c.refreshed.Add(repo, struct{}{})
	}
	c.refreshMu.Unlock()
	if refresh {
		if err := c.dir.Purge(ctx, repo.AtIdentifier()); err != nil {
			return Knot{}, err
		}
	}
	return c.KnotOf(ctx, repo)
}

// without a signer private repos can't be read
func (c *Client) SignedBy(signer *serviceauth.Signer) *Client {
	c.signer = signer
	return c
}

func (c *Client) AuthorityKnot(ctx context.Context, repo syntax.DID) (Knot, error) {
	return c.KnotOf(ctx, repo)
}

func (c *Client) KnotOf(ctx context.Context, repo syntax.DID) (Knot, error) {
	ident, err := c.dir.LookupDID(ctx, repo)
	if err != nil {
		return Knot{}, fmt.Errorf("resolving %s: %w", repo, err)
	}
	svc, ok := ident.Services[repoident.KnotServiceID]
	if !ok || svc.Type != repoident.KnotServiceType {
		svc, ok = ident.Services[repoident.LegacyKnotServiceID]
		if !ok || svc.Type != repoident.LegacyKnotServiceType {
			return Knot{}, fmt.Errorf("%s: %w", repo, ErrNoKnot)
		}
	}
	u, err := url.Parse(svc.URL)
	if err != nil || u.Host == "" || (u.Scheme != "https" && !(u.Scheme == "http" && c.dev)) {
		return Knot{}, fmt.Errorf("%s names knot endpoint %q: %w", repo, svc.URL, ErrNoKnot)
	}
	return Knot{Did: serviceauth.DidWeb(u.Host), Host: u.Host, Scheme: u.Scheme}, nil
}

func (c *Client) CloneURL(k Knot, repo syntax.DID) string {
	return fmt.Sprintf("%s/%s", c.base(k), repo)
}

func (c *Client) ReadManifest(ctx context.Context, primary Knot, repo syntax.DID, foster string) (org_tangled.RepoManifest, Knot, error) {
	var manifest org_tangled.RepoManifest
	err := c.GetRecord(ctx, primary, repo, org_tangled.RepoManifestNSID, ManifestRkey, &manifest)
	if !errors.Is(err, ErrNotFound) || foster == "" {
		return manifest, primary, err
	}
	u, parseErr := url.Parse(foster)
	if parseErr != nil || u.Host == "" {
		return manifest, primary, fmt.Errorf("foster knot %q isn't a usable url", foster)
	}
	fallback := Knot{Host: u.Host, Scheme: u.Scheme}
	manifest = org_tangled.RepoManifest{}
	err = c.GetRecord(ctx, fallback, repo, org_tangled.RepoManifestNSID, ManifestRkey, &manifest)
	return manifest, fallback, err
}

func (c *Client) GetRecord(ctx context.Context, k Knot, repo syntax.DID, collection syntax.NSID, rkey string, out any) error {
	return c.GetRecordAt(ctx, k, repo, collection, rkey, "", out)
}

func (c *Client) GetRecordAt(ctx context.Context, k Knot, repo syntax.DID, collection syntax.NSID, rkey, cid string, out any) error {
	return getRecord(ctx, c.toKnot(repo, "com.atproto.repo.getRecord"), c.base(k), repo, collection, rkey, cid, out)
}

// unsigned on purpose, a knot token never goes to a pds
func (c *Client) PdsRecord(ctx context.Context, p Pds, did syntax.DID, collection syntax.NSID, rkey string, out any) error {
	return getRecord(ctx, c.http.Do, p.base(), did, collection, rkey, "", out)
}

func getRecord(ctx context.Context, send doerFunc, base string, repo syntax.DID, collection syntax.NSID, rkey, cid string, out any) error {
	q := url.Values{}
	q.Set("repo", repo.String())
	q.Set("collection", collection.String())
	q.Set("rkey", rkey)
	if cid != "" {
		q.Set("cid", cid)
	}
	var res struct {
		Value json.RawMessage `json:"value"`
	}
	if err := getJSON(ctx, send, base, "com.atproto.repo.getRecord", q, &res); err != nil {
		return err
	}
	if out == nil {
		return nil
	}
	if err := json.Unmarshal(res.Value, out); err != nil {
		return fmt.Errorf("decoding %s/%s: %w", collection, rkey, err)
	}
	return nil
}

// a repo the knot never had comes back as ErrNotFound
func (c *Client) RepoDeleted(ctx context.Context, k Knot, repo syntax.DID) (bool, error) {
	q := url.Values{}
	q.Set("did", repo.String())
	var res struct {
		Active bool   `json:"active"`
		Status string `json:"status"`
	}
	if err := c.get(ctx, k, repo, "com.atproto.sync.getRepoStatus", q, &res); err != nil {
		return false, err
	}
	return !res.Active && res.Status == "deleted", nil
}

func (c *Client) ListRecordKeys(ctx context.Context, k Knot, repo syntax.DID, collection syntax.NSID) ([]string, error) {
	return c.SomeRecordKeys(ctx, k, repo, collection, 0)
}

func (c *Client) SomeRecordKeys(ctx context.Context, k Knot, repo syntax.DID, collection syntax.NSID, limit int) ([]string, error) {
	var keys []string
	cursor := ""
	for page := 0; ; page++ {
		if page >= maxListPages {
			return nil, fmt.Errorf("%s records of %s exceed %d pages: %w", collection, repo, maxListPages, ErrTooManyRecords)
		}
		q := url.Values{}
		q.Set("repo", repo.String())
		q.Set("collection", collection.String())
		limitPage := pageSize
		if limit > 0 {
			limitPage = min(pageSize, limit-len(keys))
		}
		q.Set("limit", fmt.Sprint(limitPage))
		if cursor != "" {
			q.Set("cursor", cursor)
		}
		var res struct {
			Records []struct {
				Uri string `json:"uri"`
			} `json:"records"`
			Cursor string `json:"cursor"`
		}
		if err := c.get(ctx, k, repo, "com.atproto.repo.listRecords", q, &res); err != nil {
			return nil, err
		}
		for _, rec := range res.Records {
			keys = append(keys, rec.Uri[strings.LastIndex(rec.Uri, "/")+1:])
			if limit > 0 && len(keys) == limit {
				return keys, nil
			}
		}
		if res.Cursor == "" || len(res.Records) == 0 {
			return keys, nil
		}
		cursor = res.Cursor
	}
}

// stops after max records, so a did with a huge collection can't turn one lookup into many requests
func (c *Client) PdsRecords(ctx context.Context, p Pds, did syntax.DID, collection syntax.NSID, max int) ([]json.RawMessage, error) {
	var values []json.RawMessage
	cursor := ""
	for page := 0; page < maxListPages && len(values) < max; page++ {
		q := url.Values{}
		q.Set("repo", did.String())
		q.Set("collection", collection.String())
		q.Set("limit", fmt.Sprint(min(pageSize, max-len(values))))
		if cursor != "" {
			q.Set("cursor", cursor)
		}
		var res struct {
			Records []struct {
				Value json.RawMessage `json:"value"`
			} `json:"records"`
			Cursor string `json:"cursor"`
		}
		if err := getJSON(ctx, c.http.Do, p.base(), "com.atproto.repo.listRecords", q, &res); err != nil {
			return nil, err
		}
		for _, rec := range res.Records {
			values = append(values, rec.Value)
		}
		if res.Cursor == "" || len(res.Records) == 0 {
			break
		}
		cursor = res.Cursor
	}
	return values, nil
}

type RecordVersion struct {
	Cid    string
	Editor syntax.DID
}

func (c *Client) ListRecordVersions(ctx context.Context, k Knot, repo syntax.DID, collection syntax.NSID, rkey string) ([]RecordVersion, error) {
	uri := fmt.Sprintf("at://%s/%s/%s", repo, collection, rkey)
	var versions []RecordVersion
	cursor := ""
	for page := 0; ; page++ {
		if page >= maxListPages {
			return nil, fmt.Errorf("versions of %s exceed %d pages", uri, maxListPages)
		}
		q := url.Values{}
		q.Set("uri", uri)
		q.Set("limit", fmt.Sprint(pageSize))
		q.Set("order", "asc")
		if cursor != "" {
			q.Set("cursor", cursor)
		}
		var out org_tangled.RepoListRecordVersions_Output
		if err := c.get(ctx, k, repo, org_tangled.RepoListRecordVersionsNSID, q, &out); err != nil {
			return nil, err
		}
		for _, v := range out.Versions {
			if v.Cid == nil {
				continue
			}
			editor, err := syntax.ParseDID(v.Editor)
			if err != nil {
				return nil, fmt.Errorf("version %s of %s has editor %q: %w", *v.Cid, uri, v.Editor, err)
			}
			versions = append(versions, RecordVersion{Cid: *v.Cid, Editor: editor})
		}
		if out.Cursor == nil || *out.Cursor == "" || len(out.Versions) == 0 {
			break
		}
		cursor = *out.Cursor
	}
	if len(versions) == 0 {
		return nil, fmt.Errorf("%s lists no versions: %w", uri, ErrNotFound)
	}
	return versions, nil
}

// git reads go over smart http to the clone url, not xrpc
func (c *Client) Git(k Knot, repo syntax.DID) *gitclient.Client {
	return gitclient.New(c.toKnot(repo, uploadPackNSID), c.CloneURL(k, repo), maxResponseBody)
}

// a failed sign reads anonymously
func (c *Client) SignGit(ctx context.Context, cloneURL string) context.Context {
	if c.signer == nil {
		return ctx
	}
	u, err := url.Parse(cloneURL)
	if err != nil {
		return ctx
	}
	repo, err := syntax.ParseDID(path.Base(u.Path))
	if err != nil {
		return ctx
	}
	return gitutil.WithHTTPHeader(ctx, cloneURL, func() string {
		token, err := c.GitToken(repo)
		if err != nil {
			return ""
		}
		return "Authorization: Bearer " + token
	})
}

func (c *Client) GitToken(repo syntax.DID) (string, error) {
	if c.signer == nil {
		return "", nil
	}
	return c.signer.Sign(repo, uploadPackNSID)
}

// aud is the repo did, not the knot's, which a foster knot can check too
func (c *Client) toKnot(repo syntax.DID, lxm syntax.NSID) doerFunc {
	return func(req *http.Request) (*http.Response, error) {
		if c.signer != nil {
			token, err := c.signer.Sign(repo, lxm)
			if err != nil {
				return nil, fmt.Errorf("signing %s for %s: %w", lxm, repo, err)
			}
			req.Header.Set("Authorization", "Bearer "+token)
		}
		return c.http.Do(req)
	}
}

type doerFunc func(*http.Request) (*http.Response, error)

func (f doerFunc) Do(req *http.Request) (*http.Response, error) {
	return f(req)
}

func (c *Client) base(k Knot) string {
	if k.Scheme != "" {
		return k.Scheme + "://" + k.Host
	}
	return hostScheme(c.dev, k.Host) + "://" + k.Host
}

// repos only keep a host, so the scheme is a guess, and dev only gets http on loopback
func hostScheme(dev bool, host string) string {
	name := host
	if h, _, err := net.SplitHostPort(host); err == nil {
		name = h
	}
	ip := net.ParseIP(name)
	if dev && (name == "localhost" || ip != nil && ip.IsLoopback()) {
		return "http"
	}
	return "https"
}

func (c *Client) get(ctx context.Context, k Knot, repo syntax.DID, method string, q url.Values, out any) error {
	return getJSON(ctx, c.toKnot(repo, syntax.NSID(method)), c.base(k), method, q, out)
}

func getJSON(ctx context.Context, send doerFunc, base, method string, q url.Values, out any) error {
	body, err := fetch(ctx, send, base, method, q)
	if err != nil {
		return err
	}
	defer body.Close()
	return json.NewDecoder(io.LimitReader(body, maxResponseBody)).Decode(out)
}

func fetch(ctx context.Context, send doerFunc, base, method string, q url.Values) (io.ReadCloser, error) {
	u := fmt.Sprintf("%s/xrpc/%s?%s", base, method, q.Encode())
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u, nil)
	if err != nil {
		return nil, err
	}
	resp, err := send(req)
	if err != nil {
		return nil, err
	}
	if resp.StatusCode == http.StatusOK {
		return resp.Body, nil
	}
	defer resp.Body.Close()
	body, _ := io.ReadAll(io.LimitReader(resp.Body, maxErrorBody))
	// only the knot naming the miss counts, a bare 404 from a proxy
	// would look like the repo is gone and wipe its secrets
	switch errorName(body) {
	case "RecordNotFound", "RepoNotFound":
		return nil, fmt.Errorf("%s: %w", method, ErrNotFound)
	case "Forbidden", "Unauthorized", "AuthenticationRequired":
		if resp.StatusCode == http.StatusForbidden || resp.StatusCode == http.StatusUnauthorized {
			return nil, fmt.Errorf("%s: %w", method, ErrDenied)
		}
	}
	return nil, fmt.Errorf("%s on %s answered %s: %s", method, req.URL.Host, resp.Status, body)
}

func errorName(body []byte) string {
	var e struct {
		Error string `json:"error"`
	}
	if json.Unmarshal(body, &e) != nil {
		return ""
	}
	return e.Error
}
