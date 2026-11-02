// Package kv keeps the EMAIL_DID namespace in sync with deliberi's email mutations, fire-and-forget.
package kv

import (
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/url"
	"strings"
	"time"
)

type EmailKV interface {
	PutEmailDid(email, did string)
	SetPrimaryEmail(did, email string)
	DeleteEmailKey(email string)
	DeletePrimaryEmail(did string)
}

type Client struct {
	apiToken string
	baseURL  string
	client   *http.Client
	logger   *slog.Logger
}

func NewClient(token, accountID, namespaceID string, logger *slog.Logger) *Client {
	if logger == nil {
		logger = slog.Default()
	}
	return &Client{
		apiToken: token,
		baseURL: fmt.Sprintf(
			"https://api.cloudflare.com/client/v4/accounts/%s/storage/kv/namespaces/%s/",
			accountID, namespaceID,
		),
		client: &http.Client{Timeout: 10 * time.Second},
		logger: logger,
	}
}

func (c *Client) PutEmailDid(email, did string) {
	c.write("put email→did", strings.ToLower(email), did)
}

func (c *Client) SetPrimaryEmail(did, email string) {
	c.write("put primary→email", "__primary:"+did, email)
}

func (c *Client) DeleteEmailKey(email string) {
	c.delete("delete email key", strings.ToLower(email))
}

func (c *Client) DeletePrimaryEmail(did string) {
	c.delete("delete primary email", "__primary:"+did)
}

func (c *Client) write(action, key, value string) {
	if c == nil {
		return
	}
	target := c.baseURL + "values/" + url.PathEscape(key)
	req, err := http.NewRequest(http.MethodPut, target, strings.NewReader(value))
	if err != nil {
		c.logger.Warn("kv "+action+" failed to build request", "err", err, "key", key)
		return
	}
	req.Header.Set("Authorization", "Bearer "+c.apiToken)
	req.Header.Set("Content-Type", "text/plain")
	resp, err := c.client.Do(req)
	if err != nil {
		c.logger.Warn("kv "+action+" request failed", "err", err, "key", key)
		return
	}
	defer resp.Body.Close()
	body, _ := io.ReadAll(io.LimitReader(resp.Body, 512))
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		c.logger.Warn("kv "+action+" rejected", "status", resp.Status, "key", key, "body", string(body))
		return
	}
	c.logger.Info("kv "+action+" ok", "key", key)
}

func (c *Client) delete(action, key string) {
	if c == nil {
		return
	}
	target := c.baseURL + "values/" + url.PathEscape(key)
	req, err := http.NewRequest(http.MethodDelete, target, nil)
	if err != nil {
		c.logger.Warn("kv "+action+" failed to build request", "err", err, "key", key)
		return
	}
	req.Header.Set("Authorization", "Bearer "+c.apiToken)
	resp, err := c.client.Do(req)
	if err != nil {
		c.logger.Warn("kv "+action+" request failed", "err", err, "key", key)
		return
	}
	defer resp.Body.Close()
	body, _ := io.ReadAll(io.LimitReader(resp.Body, 512))
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		c.logger.Warn("kv "+action+" rejected", "status", resp.Status, "key", key, "body", string(body))
		return
	}
	c.logger.Info("kv "+action+" ok", "key", key)
}
