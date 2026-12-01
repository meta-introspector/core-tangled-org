package deliberi

import (
	"context"
	"fmt"
	"net/http"
	"strings"

	"github.com/bluesky-social/indigo/atproto/syntax"
	indigoxrpc "github.com/bluesky-social/indigo/xrpc"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	pocketGetRecordNSID = "com.bad-example.pocket.getRecord"
	pocketLimit         = 64 << 10
)

type pocketClient struct {
	url string
	// pocket stores records under the token's aud, not its own did
	aud    syntax.DID
	signer *serviceauth.Signer
	http   *http.Client
}

func newPocketClient(url string, aud syntax.DID, signer *serviceauth.Signer, httpClient *http.Client) *pocketClient {
	return &pocketClient{url: strings.TrimRight(url, "/"), aud: aud, signer: signer, http: capped(httpClient, pocketLimit)}
}

func (p *pocketClient) Declaration(ctx context.Context, owner syntax.DID, slug string) (syntax.DID, error) {
	// bad rkeys get a bad request from pocket, not RecordNotFound. callers retry other errors
	if _, err := syntax.ParseRecordKey(slug); err != nil {
		return "", fmt.Errorf("%w: %q can't be a declaration: %w", errRecordNotFound, slug, err)
	}
	token, err := p.signer.Sign(p.aud, pocketGetRecordNSID)
	if err != nil {
		return "", fmt.Errorf("signing %s for pocket: %w", pocketGetRecordNSID, err)
	}
	xc := &indigoxrpc.Client{Host: p.url, Client: p.http, Auth: &indigoxrpc.AuthInfo{AccessJwt: token}}
	var out struct {
		Value org_tangled.RepoDeclaration `json:"value"`
	}
	params := map[string]any{"repo": owner.String(), "collection": org_tangled.RepoDeclarationNSID, "rkey": slug}
	if err := xc.Do(ctx, indigoxrpc.Query, "", pocketGetRecordNSID, params, nil, &out); err != nil {
		return "", named(err)
	}
	repo, err := syntax.ParseDID(out.Value.Repo)
	if err != nil {
		return "", fmt.Errorf("declaration %s/%s names repo %q: %w", owner, slug, out.Value.Repo, err)
	}
	return repo, nil
}
