//go:build linux

package microvm

import (
	"context"
	"crypto/rand"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"regexp"
	"strings"
	"sync"
	"time"

	"github.com/mdlayher/vsock"

	"tangled.org/core/spindle/netguard"
)

const (
	substituterProxyPortMin = 20000
	substituterProxyPortMax = 60000
)

type SubstituterProxy struct {
	port uint32

	ln     *vsock.Listener
	server *http.Server
}

func StartSubstituterProxy(ctx context.Context, cid uint32, upstreams []SubstituterUpstream, logger *slog.Logger) (*SubstituterProxy, error) {
	if logger == nil {
		logger = slog.Default()
	}
	logger = logger.With("where", "read_cache", "cid", cid)

	if len(upstreams) == 0 {
		return nil, nil
	}

	ln, port, err := listenRandomVsockPort(ctx)
	if err != nil {
		return nil, err
	}

	proxy := &SubstituterProxy{
		port: port,
		ln:   ln,
	}
	proxy.server = &http.Server{
		Handler:           cacheProxyHandler(upstreams, logger),
		Protocols:         cacheProxyProtocols(),
		ReadHeaderTimeout: 10 * time.Second,
	}

	filtered := &cidFilteredVsockListener{
		Listener: ln,
		cid:      cid,
		logger:   logger,
	}
	go func() {
		if err := proxy.server.Serve(filtered); err != nil && !errors.Is(err, http.ErrServerClosed) && !errors.Is(err, net.ErrClosed) {
			logger.Warn("proxy stopped", "cid", cid, "port", port, "error", err)
		}
	}()

	logger.Info("started proxy", "cid", cid, "port", port, "upstreams", len(upstreams))
	return proxy, nil
}

func (p *SubstituterProxy) Port() uint32 {
	if p == nil {
		return 0
	}
	return p.port
}

func (p *SubstituterProxy) Close() error {
	if p == nil {
		return nil
	}

	var closeErr error
	if p.server != nil {
		ctx, cancel := context.WithTimeout(context.Background(), time.Second)
		closeErr = errors.Join(closeErr, p.server.Shutdown(ctx))
		cancel()
		p.server = nil
	}
	if p.ln != nil {
		closeErr = errors.Join(closeErr, p.ln.Close())
		p.ln = nil
	}
	return closeErr
}

type cidFilteredVsockListener struct {
	*vsock.Listener
	cid    uint32
	logger *slog.Logger
}

func (l *cidFilteredVsockListener) Accept() (net.Conn, error) {
	for {
		conn, err := l.Listener.Accept()
		if err != nil {
			return nil, err
		}

		addr, ok := conn.RemoteAddr().(*vsock.Addr)
		if ok && addr.ContextID == l.cid {
			return conn, nil
		}

		l.logger.Warn("dropping proxy connection from unexpected cid", "remote", conn.RemoteAddr(), "expectedCID", l.cid)
		_ = conn.Close()
	}
}

func cacheURLForLog(raw string) string {
	switch raw {
	case "daemon", "local":
		return raw
	}
	u, err := url.Parse(raw)
	if err != nil {
		return "<unparseable>"
	}
	redacted := *u
	redacted.User = nil
	redacted.RawQuery = ""
	redacted.ForceQuery = false
	redacted.Fragment = ""
	redacted.RawFragment = ""
	return redacted.String()
}

func parseSubstituterUpstreams(raw []string) ([]*url.URL, error) {
	upstreams := make([]*url.URL, 0, len(raw))
	seen := make(map[string]struct{}, len(raw))
	for i, value := range raw {
		value = strings.TrimSpace(value)
		if value == "" {
			continue
		}
		if _, ok := seen[value]; ok {
			continue
		}
		seen[value] = struct{}{}

		parsed, err := url.Parse(value)
		if err != nil {
			return nil, fmt.Errorf("invalid cache URL at index %d: %s", i, cacheURLForLog(value))
		}
		if parsed.Scheme != "http" && parsed.Scheme != "https" {
			return nil, fmt.Errorf("cache URL at index %d (%s) uses unsupported scheme %q", i, cacheURLForLog(value), parsed.Scheme)
		}
		if parsed.Host == "" {
			return nil, fmt.Errorf("cache URL at index %d (%s) is missing host", i, cacheURLForLog(value))
		}
		upstreams = append(upstreams, parsed)
	}
	return upstreams, nil
}

type SubstituterUpstream struct {
	url *url.URL
	// guarded upstreams come from the workflow file
	// requests to them are refused for special-purpose address ranges
	guarded bool
	onHit   func(storeHash string)
}

func BuildSubstituterUpstreams(rawTrusted, rawGuarded []string) ([]SubstituterUpstream, error) {
	trusted, err := parseSubstituterUpstreams(rawTrusted)
	if err != nil {
		return nil, err
	}
	guarded, err := parseSubstituterUpstreams(rawGuarded)
	if err != nil {
		return nil, err
	}
	return mergeSubstituterUpstreams(trusted, guarded), nil
}

func mergeSubstituterUpstreams(trusted, guarded []*url.URL) []SubstituterUpstream {
	merged := make([]SubstituterUpstream, 0, len(trusted)+len(guarded))
	seen := make(map[string]struct{}, len(trusted)+len(guarded))
	for _, u := range trusted {
		if _, ok := seen[u.String()]; ok {
			continue
		}
		seen[u.String()] = struct{}{}
		merged = append(merged, SubstituterUpstream{url: u})
	}
	for _, u := range guarded {
		if _, ok := seen[u.String()]; ok {
			continue
		}
		seen[u.String()] = struct{}{}
		merged = append(merged, SubstituterUpstream{url: u, guarded: true})
	}
	return merged
}

func operatorSubstituterUpstreams(upstreams []SubstituterUpstream) []SubstituterUpstream {
	trusted := make([]SubstituterUpstream, 0, len(upstreams))
	for _, upstream := range upstreams {
		if !upstream.guarded {
			trusted = append(trusted, upstream)
		}
	}
	return trusted
}

func listenRandomVsockPort(ctx context.Context) (*vsock.Listener, uint32, error) {
	return listenRandomVsockPortFor(ctx, "random vsock port")
}

func listenRandomVsockPortFor(ctx context.Context, description string) (*vsock.Listener, uint32, error) {
	var lastErr error
	for range 32 {
		port, err := randomVsockPort()
		if err != nil {
			return nil, 0, err
		}
		ln, err := vsock.ListenContextID(vsock.Host, port, nil)
		if err == nil {
			return ln, port, nil
		}
		lastErr = err

		select {
		case <-ctx.Done():
			return nil, 0, ctx.Err()
		default:
		}
	}
	return nil, 0, fmt.Errorf("listen on %s: %w", description, lastErr)
}

func randomVsockPort() (uint32, error) {
	var data [4]byte
	if _, err := rand.Read(data[:]); err != nil {
		return 0, fmt.Errorf("allocate read vsock port: %w", err)
	}
	span := uint32(substituterProxyPortMax - substituterProxyPortMin)
	return substituterProxyPortMin + binary.BigEndian.Uint32(data[:])%span, nil
}

var proxyTransport = &http.Transport{
	Proxy:                 http.ProxyFromEnvironment,
	ForceAttemptHTTP2:     true,
	MaxIdleConns:          100,
	IdleConnTimeout:       90 * time.Second,
	TLSHandshakeTimeout:   10 * time.Second,
	ExpectContinueTimeout: 1 * time.Second,
}

// for guarded upstreams, this will refuse requests made to blocked addresses
var guardedProxyTransport = &http.Transport{
	DialContext: (&net.Dialer{
		Timeout:   30 * time.Second,
		KeepAlive: 30 * time.Second,
		Control:   netguard.RefuseSpecialPurposeAddrs,
	}).DialContext,
	ForceAttemptHTTP2:     true,
	MaxIdleConns:          100,
	IdleConnTimeout:       90 * time.Second,
	TLSHandshakeTimeout:   10 * time.Second,
	ExpectContinueTimeout: 1 * time.Second,
}

// the proxy is the cache as far as the guest is concerned, so we answer
// /nix-cache-info ourselves instead of racing the upstreams for it. merging
// those also doesn't make any sense (none of the options make sense for
// merging)
const nixCacheInfo = "StoreDir: /nix/store\nWantMassQuery: 1\nPriority: 40\n"

var (
	readNarinfoPathRe = regexp.MustCompile(`^/[0-9abcdfghijklmnpqrsvwxyz]{32}\.narinfo$`)
	readNarPathRe     = regexp.MustCompile(`^/nar/[0-9abcdfghijklmnpqrsvwxyz]{32,64}\.nar(?:\.(?:xz|zst|bz2|gz|lzip|br))?$`)
	readNarQueryRe    = regexp.MustCompile(`^$|^hash=[0-9abcdfghijklmnpqrsvwxyz]{32}$`)
)

func allowedReadCachePath(path, rawQuery string) bool {
	switch {
	case path == "/nix-cache-info", readNarinfoPathRe.MatchString(path):
		return rawQuery == ""
	default:
		return readNarPathRe.MatchString(path) && readNarQueryRe.MatchString(rawQuery)
	}
}

func cacheProxyHandler(upstreams []SubstituterUpstream, logger *slog.Logger) http.Handler {
	proxy := &httputil.ReverseProxy{
		// nothing to do here: the racing transport builds the full URL per
		// upstream, it just needs the guest's path/query left intact
		Rewrite:  func(*httputil.ProxyRequest) {},
		ErrorLog: slog.NewLogLogger(logger.Handler(), slog.LevelError),
		Transport: &parallelRacingTransport{
			upstreams:         upstreams,
			underlying:        proxyTransport,
			guardedUnderlying: guardedProxyTransport,
			logger:            logger,
		},
	}

	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet && r.Method != http.MethodHead {
			w.Header().Set("Allow", "GET, HEAD")
			http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
			return
		}
		if !allowedReadCachePath(r.URL.Path, r.URL.RawQuery) {
			http.NotFound(w, r)
			return
		}
		if r.URL.Path == "/nix-cache-info" {
			w.Header().Set("Content-Type", "text/x-nix-cache-info")
			if r.Method == http.MethodGet {
				_, _ = io.WriteString(w, nixCacheInfo)
			}
			return
		}
		proxy.ServeHTTP(w, r)
	})
}

func cacheProxyProtocols() *http.Protocols {
	protocols := new(http.Protocols)
	protocols.SetHTTP1(true)
	protocols.SetUnencryptedHTTP2(true)
	return protocols
}

func mergeQuery(base, extra string) string {
	switch {
	case base == "":
		return extra
	case extra == "":
		return base
	default:
		return base + "&" + extra
	}
}

type parallelRacingTransport struct {
	upstreams         []SubstituterUpstream
	underlying        http.RoundTripper
	guardedUnderlying http.RoundTripper
	logger            *slog.Logger
}

func (t *parallelRacingTransport) RoundTrip(req *http.Request) (*http.Response, error) {
	type result struct {
		resp  *http.Response
		err   error
		is404 bool
		idx   int
	}

	resCh := make(chan result, len(t.upstreams))
	cancels := make([]context.CancelFunc, len(t.upstreams))
	var wg sync.WaitGroup

	for i, upstream := range t.upstreams {
		wg.Add(1)
		ctx, cancel := context.WithCancel(req.Context())
		cancels[i] = cancel

		go func(idx int, target SubstituterUpstream, uCtx context.Context) {
			defer wg.Done()

			raceReq := req.Clone(uCtx)
			// rewrite to the target, joining the upstream's base path/query
			// with what the guest asked for
			raceReq.URL.Scheme = target.url.Scheme
			raceReq.URL.Host = target.url.Host
			raceReq.URL.Path = strings.TrimSuffix(target.url.Path, "/") + req.URL.Path
			raceReq.URL.RawQuery = mergeQuery(target.url.RawQuery, req.URL.RawQuery)
			// Host wins over URL.Host for the outgoing Host header, and the
			// reverse proxy preserves the guest's (127.0.0.1:<port>), which
			// host-routed upstreams like fastly reject with a 421
			raceReq.Host = target.url.Host
			// the transport doesn't turn URL userinfo into basic auth, only
			// http.Client does, so do it ourselves
			if user := target.url.User; user != nil {
				password, _ := user.Password()
				raceReq.SetBasicAuth(user.Username(), password)
			}

			rt := t.underlying
			if target.guarded {
				rt = t.guardedUnderlying
			}
			resp, err := rt.RoundTrip(raceReq)
			if err != nil {
				resCh <- result{err: err, idx: idx}
				return
			}
			if resp.StatusCode == http.StatusNotFound {
				_ = resp.Body.Close() // don't care about the body of a 404
				resCh <- result{is404: true, idx: idx}
				return
			}
			if resp.StatusCode >= 400 {
				// an erroring upstream must not win over a healthy one
				_ = resp.Body.Close()
				resCh <- result{err: fmt.Errorf("upstream returned status %d", resp.StatusCode), idx: idx}
				return
			}
			// yay, ok
			resCh <- result{resp: resp, idx: idx}
		}(i, upstream, ctx)
	}

	go func() {
		wg.Wait()
		close(resCh)
	}()

	var total404s int
	for res := range resCh {
		if res.is404 {
			total404s++
			if total404s == len(t.upstreams) {
				for _, cancel := range cancels {
					cancel()
				}
				return &http.Response{
					StatusCode: http.StatusNotFound,
					Body:       io.NopCloser(strings.NewReader("404 nix path not found")),
					Header:     make(http.Header),
					Request:    req,
				}, nil
			}
			continue
		}

		if res.err != nil {
			if !errors.Is(res.err, context.Canceled) {
				t.logger.Warn("upstream failed",
					"path", sanitizeExternalText(req.URL.Path),
					"error", sanitizeExternalText(res.err.Error()),
				)
			}
			continue
		}

		// cancel other requests
		for i, cancel := range cancels {
			if i != res.idx {
				cancel()
			}
		}
		if hit := t.upstreams[res.idx].onHit; hit != nil && res.resp.StatusCode == http.StatusOK && readNarinfoPathRe.MatchString(req.URL.Path) {
			hit(strings.TrimSuffix(strings.TrimPrefix(req.URL.Path, "/"), ".narinfo"))
		}
		return res.resp, nil
	}

	for _, cancel := range cancels {
		cancel()
	}
	return nil, errors.New("all upstreams failed or timed out")
}
