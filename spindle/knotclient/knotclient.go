// Package knotclient reads a knot through the com.atproto repo calls.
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
	"strings"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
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
)

var (
	ErrTooManyRecords = errors.New("more records than spindle pages through")
	ErrNotFound       = errors.New("record not found on the knot")
	ErrNoKnot         = errors.New("repo did document names no knot")
	ErrPathNotFound   = errors.New("path not found on the knot")
	ErrBlobTooLarge   = errors.New("blob is larger than spindle reads")
	ErrRefNotFound    = errors.New("branch or tag not found on the knot")
)

type Knot struct {
	Did  syntax.DID // the knot's did:web
	Host string     // host[:port], the form spindle's repos table keeps in Knot
	// empty when only a host is known, then base picks one from dev and the host
	Scheme string
}

type Client struct {
	dir  identity.Directory
	http *http.Client
	dev  bool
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
	}
}

func New(dir identity.Directory, httpClient *http.Client, dev bool) *Client {
	return &Client{dir: dir, http: httpClient, dev: dev}
}

func (c *Client) KnotOf(ctx context.Context, repo syntax.DID) (Knot, error) {
	ident, err := c.dir.LookupDID(ctx, repo)
	if err != nil {
		return Knot{}, fmt.Errorf("resolving %s: %w", repo, err)
	}
	svc, ok := ident.Services[repoident.KnotServiceID]
	if !ok || svc.Type != repoident.KnotServiceType {
		return Knot{}, fmt.Errorf("%s: %w", repo, ErrNoKnot)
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

func (c *Client) GetRecord(ctx context.Context, k Knot, repo syntax.DID, collection syntax.NSID, rkey string, out any) error {
	return c.GetRecordAt(ctx, k, repo, collection, rkey, "", out)
}

func (c *Client) GetRecordAt(ctx context.Context, k Knot, repo syntax.DID, collection syntax.NSID, rkey, cid string, out any) error {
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
	if err := c.get(ctx, k, "com.atproto.repo.getRecord", q, &res); err != nil {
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

func (c *Client) ListRecordKeys(ctx context.Context, k Knot, repo syntax.DID, collection syntax.NSID) ([]string, error) {
	var keys []string
	cursor := ""
	for page := 0; ; page++ {
		if page >= maxListPages {
			return nil, fmt.Errorf("%s records of %s exceed %d pages: %w", collection, repo, maxListPages, ErrTooManyRecords)
		}
		q := url.Values{}
		q.Set("repo", repo.String())
		q.Set("collection", collection.String())
		q.Set("limit", fmt.Sprint(pageSize))
		if cursor != "" {
			q.Set("cursor", cursor)
		}
		var res struct {
			Records []struct {
				Uri string `json:"uri"`
			} `json:"records"`
			Cursor string `json:"cursor"`
		}
		if err := c.get(ctx, k, "com.atproto.repo.listRecords", q, &res); err != nil {
			return nil, err
		}
		for _, rec := range res.Records {
			keys = append(keys, rec.Uri[strings.LastIndex(rec.Uri, "/")+1:])
		}
		if res.Cursor == "" || len(res.Records) == 0 {
			return keys, nil
		}
		cursor = res.Cursor
	}
}

// stops after max records, so a did with a huge collection can't turn one lookup into many requests
func (c *Client) ListRecords(ctx context.Context, k Knot, repo syntax.DID, collection syntax.NSID, max int) ([]json.RawMessage, error) {
	var values []json.RawMessage
	cursor := ""
	for page := 0; page < maxListPages && len(values) < max; page++ {
		q := url.Values{}
		q.Set("repo", repo.String())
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
		if err := c.get(ctx, k, "com.atproto.repo.listRecords", q, &res); err != nil {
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
		if err := c.get(ctx, k, org_tangled.RepoListRecordVersionsNSID, q, &out); err != nil {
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

func (c *Client) GetBranch(ctx context.Context, k Knot, repo syntax.DID, name string) (string, error) {
	q := url.Values{}
	q.Set("repo", repo.String())
	q.Set("name", name)
	var out org_tangled.GitGetBranch_Output
	if err := c.get(ctx, k, org_tangled.GitGetBranchNSID, q, &out); err != nil {
		return "", err
	}
	return out.Hash, nil
}

type TreeEntry struct {
	Name string
	Mode string // octal, as the knot sends it
	Size int64
}

// GetTree gives ErrPathNotFound when ref has no such directory
func (c *Client) GetTree(ctx context.Context, k Knot, repo syntax.DID, ref, path string) ([]TreeEntry, error) {
	q := url.Values{}
	q.Set("repo", repo.String())
	q.Set("ref", ref)
	q.Set("path", path)
	var out org_tangled.GitGetTree_Output
	if err := c.get(ctx, k, org_tangled.GitGetTreeNSID, q, &out); err != nil {
		return nil, err
	}
	entries := make([]TreeEntry, 0, len(out.Entries))
	for _, e := range out.Entries {
		if e != nil {
			entries = append(entries, TreeEntry{Name: e.Name, Mode: e.Mode, Size: e.Size})
		}
	}
	return entries, nil
}

// GetBlob gives ErrPathNotFound when ref has no such file, ErrBlobTooLarge past the response cap
func (c *Client) GetBlob(ctx context.Context, k Knot, repo syntax.DID, ref, path string) ([]byte, error) {
	q := url.Values{}
	q.Set("repo", repo.String())
	q.Set("ref", ref)
	q.Set("path", path)
	body, err := c.fetch(ctx, k, org_tangled.GitGetBlobNSID, q)
	if err != nil {
		return nil, err
	}
	defer body.Close()
	data, err := io.ReadAll(io.LimitReader(body, maxResponseBody+1))
	if err != nil {
		return nil, err
	}
	if len(data) > maxResponseBody {
		return nil, fmt.Errorf("%s of %s: %w", path, repo, ErrBlobTooLarge)
	}
	return data, nil
}

// the oid of the commit the tag points at, peeled when the tag is annotated
func (c *Client) GetTag(ctx context.Context, k Knot, repo syntax.DID, name string) (string, error) {
	q := url.Values{}
	q.Set("repo", repo.String())
	q.Set("tag", name)
	var out org_tangled.GitGetTag_Output
	if err := c.get(ctx, k, org_tangled.GitGetTagNSID, q, &out); err != nil {
		return "", err
	}
	return out.Oid, nil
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

// no service auth yet, so private repos would need it added here
func (c *Client) get(ctx context.Context, k Knot, method string, q url.Values, out any) error {
	body, err := c.fetch(ctx, k, method, q)
	if err != nil {
		return err
	}
	defer body.Close()
	return json.NewDecoder(io.LimitReader(body, maxResponseBody)).Decode(out)
}

func (c *Client) fetch(ctx context.Context, k Knot, method string, q url.Values) (io.ReadCloser, error) {
	u := fmt.Sprintf("%s/xrpc/%s?%s", c.base(k), method, q.Encode())
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u, nil)
	if err != nil {
		return nil, err
	}
	resp, err := c.http.Do(req)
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
	case "BranchNotFound", "RefNotFound":
		return nil, fmt.Errorf("%s: %w", method, ErrRefNotFound)
	case "PathNotFound", "FileNotFound":
		return nil, fmt.Errorf("%s: %w", method, ErrPathNotFound)
	}
	return nil, fmt.Errorf("%s on %s answered %s: %s", method, k.Host, resp.Status, body)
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
