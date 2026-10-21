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
	ErrNotFound = errors.New("record not found on the knot")
	ErrNoKnot   = errors.New("repo did document names no knot")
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
func HTTPClient(dev bool) *http.Client {
	dialer := &net.Dialer{Timeout: timeout}
	if !dev {
		dialer.Control = netguard.RefuseSpecialPurposeAddrs
	}
	return &http.Client{
		Timeout:   timeout,
		Transport: &http.Transport{DialContext: dialer.DialContext, TLSHandshakeTimeout: tlsTimeout},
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

// the record as it was at that version, the newest one when cid is empty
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
			return nil, fmt.Errorf("%s records of %s exceed %d pages", collection, repo, maxListPages)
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

type RecordVersion struct {
	Cid    string
	Editor syntax.DID
}

// every version of a record, oldest first. a version the knot lists without a cid was a
// removal, so it is left out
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
	u := fmt.Sprintf("%s/xrpc/%s?%s", c.base(k), method, q.Encode())
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, u, nil)
	if err != nil {
		return err
	}
	resp, err := c.http.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		body, _ := io.ReadAll(io.LimitReader(resp.Body, maxErrorBody))
		// only the knot naming the miss counts, a bare 404 from a proxy in front of it
		// would otherwise read as the repo being gone and wipe its secrets
		if isNotFound(body) {
			return fmt.Errorf("%s: %w", method, ErrNotFound)
		}
		return fmt.Errorf("%s on %s answered %s: %s", method, k.Host, resp.Status, body)
	}
	return json.NewDecoder(io.LimitReader(resp.Body, maxResponseBody)).Decode(out)
}

func isNotFound(body []byte) bool {
	var e struct {
		Error string `json:"error"`
	}
	return json.Unmarshal(body, &e) == nil && (e.Error == "RecordNotFound" || e.Error == "RepoNotFound")
}
