package knotacl

import (
	"context"
	"fmt"
	"log/slog"
	"net/http"
	"slices"
	"time"

	indigoxrpc "github.com/bluesky-social/indigo/xrpc"
	"tangled.org/core/api/tangled"
	"tangled.org/core/xrpc/serviceauth"
)

const (
	listPageLimit   = 1000
	maxListPages    = 256
	requestTimeout  = 5 * time.Second
	listDrainBudget = 30 * time.Second
)

type Client struct {
	dev    bool
	http   *http.Client
	logger *slog.Logger
}

func NewClient(dev bool, logger *slog.Logger) *Client {
	return &Client{dev: dev, http: &http.Client{Timeout: requestTimeout}, logger: logger}
}

func (c *Client) xrpcClient(host string) *indigoxrpc.Client {
	scheme := "https"
	if c.dev {
		scheme = "http"
	}
	return &indigoxrpc.Client{
		Host:   fmt.Sprintf("%s://%s", scheme, host),
		Client: c.http,
	}
}

func (c *Client) GetKnotMembers(ctx context.Context, host string) ([]string, error) {
	return getRoster(c, ctx, host, serviceauth.DidWeb(host).String(),
		func(ctx context.Context, xc *indigoxrpc.Client, cursor, subject string) ([]string, *string, error) {
			out, err := tangled.KnotListMembers(ctx, xc, cursor, listPageLimit, 0, "", subject)
			if err != nil {
				return nil, nil, err
			}
			return mapSlice(out.Items, func(i *tangled.KnotListMembers_ListItem) string { return i.Subject }), out.Cursor, nil
		},
		func() {
			c.logger.Warn("knot member list truncated before draining all pages", "host", host, "limit", maxListPages)
		})
}

func (c *Client) GetRepoCollaborators(ctx context.Context, host, repoDid string) ([]string, error) {
	return getRoster(c, ctx, host, repoDid,
		func(ctx context.Context, xc *indigoxrpc.Client, cursor, subject string) ([]string, *string, error) {
			out, err := tangled.RepoListCollaborators(ctx, xc, cursor, listPageLimit, 0, "", subject)
			if err != nil {
				return nil, nil, err
			}
			return mapSlice(out.Items, func(i *tangled.RepoListCollaborators_ListItem) string { return i.Subject }), out.Cursor, nil
		},
		func() {
			c.logger.Warn("repo collaborator list truncated before draining all pages", "host", host, "repoDid", repoDid, "limit", maxListPages)
		})
}

func drainList(
	page func(cursor string) ([]string, *string, error),
) (subjects []string, truncated bool, err error) {
	seen := make(map[string]struct{})
	cursor := ""
	for {
		if len(seen) >= maxListPages {
			return subjects, true, nil
		}
		if _, repeated := seen[cursor]; repeated {
			return subjects, true, nil
		}
		seen[cursor] = struct{}{}
		items, next, err := page(cursor)
		if err != nil {
			return nil, false, err
		}
		subjects = append(subjects, items...)
		if len(items) == 0 || next == nil || *next == "" {
			return subjects, false, nil
		}
		cursor = *next
	}
}

func getRoster(
	c *Client,
	ctx context.Context,
	host, subject string,
	list func(ctx context.Context, xc *indigoxrpc.Client, cursor, subject string) ([]string, *string, error),
	warn func(),
) ([]string, error) {
	ctx, cancel := context.WithTimeout(ctx, listDrainBudget)
	defer cancel()

	xc := c.xrpcClient(host)
	subjects, truncated, err := drainList(
		func(cursor string) ([]string, *string, error) { return list(ctx, xc, cursor, subject) },
	)
	if err != nil {
		return nil, err
	}
	if truncated {
		warn()
	}
	return dedup(subjects), nil
}

func dedup(subjects []string) []string {
	slices.Sort(subjects)
	return slices.Compact(subjects)
}

func mapSlice[T, U any](items []T, f func(T) U) []U {
	out := make([]U, len(items))
	for i, it := range items {
		out[i] = f(it)
	}
	return out
}
