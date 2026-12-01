package deliberi

import (
	"bytes"
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/bluesky-social/indigo/api/atproto"
	"github.com/bluesky-social/indigo/atproto/atdata"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/bluesky-social/indigo/lex/util"
	indigoxrpc "github.com/bluesky-social/indigo/xrpc"
	"github.com/ipfs/go-cid"
	"github.com/ipld/go-car"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/repoident"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	mirrorLimit   = 16 << 20
	describeLimit = 64 << 10

	listRecordsNSID = "com.atproto.repo.listRecords"
)

var (
	errSpaceNotFound  = errors.New("the knot doesn't list this space")
	errSinceTooOld    = errors.New("the knot's oplog no longer reaches back that far")
	errRecordNotFound = errors.New("no such record")
	errTooLarge       = errors.New("response too large")
	errBudgetSpent    = errors.New("the sync's byte budget is spent")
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

type mirrorClient struct {
	url            string
	did            syntax.DID
	signer         *serviceauth.Signer
	dir            identity.Directory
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
		http:     capped(mirrorHttp, mirrorLimit),
		knotHttp: capped(knotHttp, describeLimit),
		scheme:   scheme,
		knots:    map[string]syntax.DID{},
	}
}

func capped(client *http.Client, limit int64) *http.Client {
	clone := *client
	clone.Transport = cappedTransport{RoundTripper: cmp.Or(client.Transport, http.DefaultTransport), limit: limit}
	return &clone
}

type cappedTransport struct {
	http.RoundTripper
	limit int64
}

func (t cappedTransport) RoundTrip(req *http.Request) (*http.Response, error) {
	resp, err := t.RoundTripper.RoundTrip(req)
	if err == nil {
		left, _ := req.Context().Value(budgetKey{}).(*atomic.Int64)
		resp.Body = &cappedBody{ReadCloser: resp.Body, limit: t.limit, left: left}
	}
	return resp, err
}

type cappedBody struct {
	io.ReadCloser
	limit, read int64
	left        *atomic.Int64
}

func (b *cappedBody) Read(p []byte) (int, error) {
	n, err := b.ReadCloser.Read(p)
	if b.read += int64(n); b.read > b.limit {
		return 0, errTooLarge
	}
	if b.left != nil && b.left.Add(-int64(n)) < 0 {
		return 0, errBudgetSpent
	}
	return n, err
}

type budgetKey struct{}

// only response bodies read through cappedTransport count, not requests
func withBudget(ctx context.Context, bytes int64) context.Context {
	left := new(atomic.Int64)
	left.Store(bytes)
	return context.WithValue(ctx, budgetKey{}, left)
}

type viaKnot struct {
	c    *mirrorClient
	knot syntax.DID
}

func (v viaKnot) LexDo(ctx context.Context, kind, inputEncoding, method string, params map[string]any, body, out any) error {
	err := v.call(ctx, kind, inputEncoding, method, params, body, out)
	if v.knot == "" || kind != util.Query || !retryablePrivateRead(err) {
		return err
	}

	retryCtx, cancel := context.WithTimeout(ctx, 2*time.Second)
	defer cancel()
	for _, delay := range []time.Duration{150 * time.Millisecond, 400 * time.Millisecond} {
		select {
		case <-retryCtx.Done():
			return err
		case <-time.After(delay):
		}
		if blocks, ok := out.(*bytes.Buffer); ok {
			blocks.Reset()
		}
		err = v.call(retryCtx, kind, inputEncoding, method, params, body, out)
		if !retryablePrivateRead(err) {
			break
		}
	}
	return err
}

func retryablePrivateRead(err error) bool {
	var xe *indigoxrpc.Error
	if errors.As(err, &xe) {
		return xe.StatusCode == http.StatusServiceUnavailable || xe.StatusCode == http.StatusTooManyRequests
	}
	var ne net.Error
	return errors.As(err, &ne) && ne.Timeout()
}

func (v viaKnot) call(ctx context.Context, kind, inputEncoding, method string, params map[string]any, body, out any) error {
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

// a knot isn't always did:web of its host. ask describeKnot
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

// indigo only puts plc 410 tombstones in the error text, not ErrDIDNotFound
func (c *mirrorClient) RepoGone(ctx context.Context, repo syntax.DID) (bool, error) {
	if err := c.dir.Purge(ctx, repo.AtIdentifier()); err != nil {
		return false, fmt.Errorf("purging %s: %w", repo, err)
	}
	_, err := c.dir.LookupDID(ctx, repo)
	switch {
	case errors.Is(err, identity.ErrDIDNotFound), err != nil && strings.Contains(err.Error(), "status 410"):
		return true, nil
	case err != nil:
		return false, fmt.Errorf("resolving %s: %w", repo, err)
	}
	return false, nil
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

func (c *mirrorClient) Record(ctx context.Context, knot, repo syntax.DID, recordCID string) (json.RawMessage, error) {
	want, err := cid.Decode(recordCID)
	if err != nil {
		return nil, err
	}
	blocks, err := atproto.SyncGetBlocks(ctx, viaKnot{c, knot}, []string{recordCID}, repo.String())
	if err != nil {
		return nil, named(err)
	}
	reader, err := car.NewCarReaderWithOptions(bytes.NewReader(blocks), car.WithErrorOnEmptyRoots(false))
	if err != nil {
		return nil, err
	}
	for {
		block, err := reader.Next()
		if errors.Is(err, io.EOF) {
			return nil, errRecordNotFound
		}
		if err != nil {
			return nil, err
		}
		if !block.Cid().Equals(want) {
			continue
		}
		value, err := atdata.UnmarshalCBOR(block.RawData())
		if err != nil {
			return nil, err
		}
		return json.Marshal(value)
	}
}

func (c *mirrorClient) Ops(ctx context.Context, knot, repo syntax.DID, since, cursor string) (*org_tangled.SpaceListRepoOps_Output, error) {
	out, err := org_tangled.SpaceListRepoOps(ctx, viaKnot{c, knot}, cursor, 1000, since, repo.String())
	return out, named(err)
}

func (c *mirrorClient) PrivateRepos(ctx context.Context, cursor string) (*org_tangled.TempRepoListPrivateRepos_Output, error) {
	return org_tangled.TempRepoListPrivateRepos(ctx, viaKnot{c: c}, cursor, 1000)
}
