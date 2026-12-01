package oauth

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"

	indigooauth "github.com/bluesky-social/indigo/atproto/auth/oauth"
	"tangled.org/core/api/org_tangled"
)

const (
	pocketServiceFragment = "#tangled_pocket"
	pocketGetRecord       = "com.bad-example.pocket.getRecord"
	pocketPutRecord       = "com.bad-example.pocket.putRecord"
)

func (c *Client) putPocketRepoRecord(ctx context.Context, session *indigooauth.ClientSession, rkey string, record *org_tangled.RepoDeclaration) error {
	existing, err := c.existingPocketRepoRecord(ctx, session, rkey)
	if err != nil {
		return err
	}
	if existing != "" {
		if existing != record.Repo {
			return errors.New("a pocket declaration already names a different repository")
		}
		return nil
	}

	input, err := json.Marshal(map[string]any{
		"collection": org_tangled.RepoDeclarationNSID,
		"rkey":       rkey,
		"record":     record,
	})
	if err != nil {
		return err
	}
	resp, err := c.pocketRequest(ctx, session, http.MethodPost, pocketPutRecord, nil, bytes.NewReader(input))
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return fmt.Errorf("pocket declaration write returned HTTP %d", resp.StatusCode)
	}
	return nil
}

func (c *Client) existingPocketRepoRecord(ctx context.Context, session *indigooauth.ClientSession, rkey string) (string, error) {
	query := url.Values{"collection": {org_tangled.RepoDeclarationNSID}, "rkey": {rkey}}
	resp, err := c.pocketRequest(ctx, session, http.MethodGet, pocketGetRecord, query, nil)
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	body := json.NewDecoder(io.LimitReader(resp.Body, 64<<10))
	if resp.StatusCode != http.StatusOK {
		var failure struct {
			Error string `json:"error"`
		}
		if (resp.StatusCode == http.StatusNotFound || resp.StatusCode == http.StatusBadRequest) &&
			body.Decode(&failure) == nil && (failure.Error == "RecordNotFound" || failure.Error == "NotFound") {
			return "", nil
		}
		return "", fmt.Errorf("pocket declaration lookup returned HTTP %d", resp.StatusCode)
	}
	var out struct {
		Value org_tangled.RepoDeclaration `json:"value"`
	}
	if err := body.Decode(&out); err != nil || out.Value.Repo == "" {
		return "", errors.New("pocket returned an invalid declaration")
	}
	return out.Value.Repo, nil
}

func (c *Client) pocketRequest(ctx context.Context, session *indigooauth.ClientSession, method, nsid string, query url.Values, body io.Reader) (*http.Response, error) {
	token, err := mintServiceToken(ctx, session, c.cfg.PocketServiceDid+pocketServiceFragment, nsid)
	if err != nil {
		return nil, err
	}
	endpoint := c.cfg.BobbinURL + "/xrpc/" + nsid
	if len(query) != 0 {
		endpoint += "?" + query.Encode()
	}
	req, err := http.NewRequestWithContext(ctx, method, endpoint, body)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Authorization", "Bearer "+token)
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	return c.doWithoutRedirect(req)
}
