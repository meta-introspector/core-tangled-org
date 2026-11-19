package deliberi

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"strings"
	"sync"

	"github.com/bluesky-social/indigo/api/atproto"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/bluesky-social/indigo/lex/util"
	indigoxrpc "github.com/bluesky-social/indigo/xrpc"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/repoident"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	listRecordsNSID = "com.atproto.repo.listRecords"
	getRecordNSID   = "com.atproto.repo.getRecord"
)

var (
	errSpaceNotFound  = errors.New("the knot doesn't list this space")
	errSinceTooOld    = errors.New("the knot's oplog no longer reaches back that far")
	errRecordNotFound = errors.New("the knot has no such record")
)

type mirrorRecord struct {
	Uri   string          `json:"uri"`
	Cid   string          `json:"cid"`
	Value json.RawMessage `json:"value"`
}

type recordsPage struct {
	Records []mirrorRecord `json:"records"`
	Cursor  string         `json:"cursor"`
}

// reads private repos through the mirror with deliberi's own did, which the mirror lists as a reader
type mirrorClient struct {
	url    string
	did    syntax.DID
	signer *serviceauth.Signer
	dir    identity.Directory
	// the mirror, and the knot for describeKnot
	http, knotHttp *http.Client
	scheme         repoident.SchemePolicy

	mu    sync.Mutex
	knots map[string]syntax.DID
}

func newMirrorClient(url string, did syntax.DID, signer *serviceauth.Signer, dir identity.Directory, mirrorHttp, knotHttp *http.Client, scheme repoident.SchemePolicy) *mirrorClient {
	return &mirrorClient{
		url:      strings.TrimRight(url, "/"),
		did:      did,
		signer:   signer,
		dir:      dir,
		http:     mirrorHttp,
		knotHttp: knotHttp,
		scheme:   scheme,
		knots:    map[string]syntax.DID{},
	}
}

// signs each call for the mirror and names the knot it relays to. the token binds the method, which
// the generated calls only pass to LexDo, so the signing has to happen here
type viaKnot struct {
	c    *mirrorClient
	knot syntax.DID
}

func (v viaKnot) LexDo(ctx context.Context, kind, inputEncoding, method string, params map[string]any, body, out any) error {
	token, err := v.c.signer.Sign(v.c.did, syntax.NSID(method))
	if err != nil {
		return fmt.Errorf("signing %s for the mirror: %w", method, err)
	}
	xc := &indigoxrpc.Client{Host: v.c.url, Client: v.c.http, Auth: &indigoxrpc.AuthInfo{AccessJwt: token}}
	if v.knot != "" {
		xc.Headers = map[string]string{"atproto-proxy": v.knot.String() + "#tangled_knot"}
	}
	return xc.Do(ctx, kind, inputEncoding, method, params, body, out)
}

// the errors a worker acts on, named by the knot and passed through the mirror as they are
func named(err error) error {
	var xe *indigoxrpc.XRPCError
	if !errors.As(err, &xe) {
		return err
	}
	switch xe.ErrStr {
	case "SpaceNotFound":
		return fmt.Errorf("%w: %w", errSpaceNotFound, err)
	case "SinceTooOld":
		return fmt.Errorf("%w: %w", errSinceTooOld, err)
	case "RecordNotFound":
		return fmt.Errorf("%w: %w", errRecordNotFound, err)
	}
	return err
}

// the knot's did is what the mirror's atproto-proxy names, and it isn't always did:web of its host
func (c *mirrorClient) KnotOf(ctx context.Context, repo syntax.DID) (syntax.DID, error) {
	ident, err := c.dir.LookupDID(ctx, repo)
	if err != nil {
		return "", fmt.Errorf("resolving %s: %w", repo, err)
	}
	endpoint, err := repoident.KnotURLFromIdentity(ident, c.scheme)
	if err != nil {
		return "", fmt.Errorf("%s: %w", repo, err)
	}

	c.mu.Lock()
	known, ok := c.knots[endpoint.Host()]
	c.mu.Unlock()
	if ok {
		return known, nil
	}
	described, err := org_tangled.KnotDescribeKnot(ctx, &indigoxrpc.Client{Host: endpoint.String(), Client: c.knotHttp})
	if err != nil {
		return "", fmt.Errorf("asking %s who it is: %w", endpoint, err)
	}
	did, err := syntax.ParseDID(described.Did)
	if err != nil {
		return "", fmt.Errorf("%s describes itself as %q: %w", endpoint, described.Did, err)
	}
	c.mu.Lock()
	c.knots[endpoint.Host()] = did
	c.mu.Unlock()
	return did, nil
}

func (c *mirrorClient) Tip(ctx context.Context, knot, repo syntax.DID) (string, error) {
	out, err := atproto.SyncGetLatestCommit(ctx, viaKnot{c, knot}, repo.String())
	if err != nil {
		return "", err
	}
	return out.Rev, nil
}

func (c *mirrorClient) Collections(ctx context.Context, knot, repo syntax.DID) ([]string, error) {
	out, err := atproto.RepoDescribeRepo(ctx, viaKnot{c, knot}, repo.String())
	if err != nil {
		return nil, err
	}
	return out.Collections, nil
}

func (c *mirrorClient) Records(ctx context.Context, knot, repo syntax.DID, collection, cursor string) (recordsPage, error) {
	var out recordsPage
	params := map[string]any{"repo": repo.String(), "collection": collection, "limit": 100}
	if cursor != "" {
		params["cursor"] = cursor
	}
	err := viaKnot{c, knot}.LexDo(ctx, util.Query, "", listRecordsNSID, params, nil, &out)
	return out, err
}

func (c *mirrorClient) Record(ctx context.Context, knot, repo syntax.DID, collection, rkey string) (mirrorRecord, error) {
	var out mirrorRecord
	params := map[string]any{"repo": repo.String(), "collection": collection, "rkey": rkey}
	err := viaKnot{c, knot}.LexDo(ctx, util.Query, "", getRecordNSID, params, nil, &out)
	return out, named(err)
}

func (c *mirrorClient) Ops(ctx context.Context, knot, repo syntax.DID, since, cursor string) (*org_tangled.SpaceListRepoOps_Output, error) {
	out, err := org_tangled.SpaceListRepoOps(ctx, viaKnot{c, knot}, cursor, 1000, since, repo.String())
	return out, named(err)
}

func (c *mirrorClient) PrivateRepos(ctx context.Context, cursor string) (*org_tangled.TempRepoListPrivateRepos_Output, error) {
	return org_tangled.TempRepoListPrivateRepos(ctx, viaKnot{c: c}, cursor, 1000)
}
