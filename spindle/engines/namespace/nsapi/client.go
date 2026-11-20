// Package nsapi is a client for the namespace iam, compute and command apis
package nsapi

import (
	"context"
	"crypto/tls"
	"errors"
	"fmt"
	"math/rand/v2"
	"net"
	"net/url"
	"slices"
	"sync"
	"time"

	"google.golang.org/grpc"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/credentials"
	"google.golang.org/grpc/keepalive"
	"google.golang.org/grpc/metadata"
	"google.golang.org/grpc/status"
)

const (
	defaultCallTimeout   = 45 * time.Second
	defaultRetryBackoff  = 500 * time.Millisecond
	defaultRetryAttempts = 4
	keepaliveTime        = 5 * time.Minute
)

// Client calls the namespace iam, compute and command apis
//
// it keeps one connection per endpoint and retries calls that are safe to
// retry. it holds no credential, each call takes the Token for its workspace
type Client struct {
	iam           *url.URL
	compute       *url.URL
	conns         connPool
	callTimeout   time.Duration
	retryBackoff  time.Duration
	retryAttempts int
}

// Option changes a Client that NewClient makes
type Option func(*Client)

// WithDialOptions adds grpc dial options, tests use it to dial a fake
func WithDialOptions(opts ...grpc.DialOption) Option {
	return func(c *Client) { c.conns.opts = append(c.conns.opts, opts...) }
}

// WithCallTimeout sets the limit for each attempt of a unary call
func WithCallTimeout(d time.Duration) Option {
	return func(c *Client) { c.callTimeout = d }
}

// WithRetry sets the first backoff and the number of attempts
func WithRetry(backoff time.Duration, attempts int) Option {
	return func(c *Client) { c.retryBackoff, c.retryAttempts = backoff, attempts }
}

// NewClient makes a client for the iam and compute endpoints
func NewClient(iam, compute *url.URL, opts ...Option) *Client {
	c := &Client{
		iam:     iam,
		compute: compute,
		conns: connPool{
			opts: []grpc.DialOption{
				grpc.WithTransportCredentials(credentials.NewTLS(&tls.Config{MinVersion: tls.VersionTLS12})),
				grpc.WithKeepaliveParams(keepalive.ClientParameters{Time: keepaliveTime, Timeout: 20 * time.Second}),
			},
			conns: map[string]*grpc.ClientConn{},
		},
		callTimeout:   defaultCallTimeout,
		retryBackoff:  defaultRetryBackoff,
		retryAttempts: defaultRetryAttempts,
	}
	for _, opt := range opts {
		opt(c)
	}
	return c
}

// ParseEndpoint reads an https url with a host
func ParseEndpoint(s string) (*url.URL, error) {
	u, err := url.Parse(s)
	if err != nil || u.Scheme != "https" || u.Hostname() == "" {
		return nil, fmt.Errorf("`%s` is not an HTTPS URL", s)
	}
	return u, nil
}

var (
	idempotent = []codes.Code{codes.Unavailable, codes.DeadlineExceeded}
	unsent     = []codes.Code{codes.Unavailable}
)

func (c *Client) call(ctx context.Context, retry []codes.Code, fn func(context.Context) error) error {
	backoff := c.retryBackoff
	for attempt := 1; ; attempt++ {
		callCtx, cancel := context.WithTimeout(ctx, c.callTimeout)
		err := fn(callCtx)
		cancel()
		if err == nil || ctx.Err() != nil || attempt >= c.retryAttempts || !slices.Contains(retry, status.Code(err)) {
			return err
		}
		select {
		case <-ctx.Done():
			return err
		case <-time.After(backoff/2 + rand.N(backoff)):
		}
		backoff *= 2
	}
}

type connPool struct {
	opts  []grpc.DialOption
	mu    sync.Mutex
	conns map[string]*grpc.ClientConn
}

func (p *connPool) get(endpoint *url.URL) (*grpc.ClientConn, error) {
	port := endpoint.Port()
	if port == "" {
		port = "443"
	}
	target := net.JoinHostPort(endpoint.Hostname(), port)
	p.mu.Lock()
	defer p.mu.Unlock()
	if conn, ok := p.conns[target]; ok {
		return conn, nil
	}
	conn, err := grpc.NewClient(target, p.opts...)
	if err != nil {
		return nil, err
	}
	p.conns[target] = conn
	return conn, nil
}

func bearer(ctx context.Context, t Token) (context.Context, error) {
	if t.IsZero() {
		return nil, errors.New("no workspace token")
	}
	return metadata.AppendToOutgoingContext(ctx, "authorization", "Bearer "+*t.bearer), nil
}

func (p *connPool) close() error {
	p.mu.Lock()
	defer p.mu.Unlock()
	var errs []error
	for target, conn := range p.conns {
		errs = append(errs, conn.Close())
		delete(p.conns, target)
	}
	return errors.Join(errs...)
}

// Close closes all connections
func (c *Client) Close() error { return c.conns.close() }
