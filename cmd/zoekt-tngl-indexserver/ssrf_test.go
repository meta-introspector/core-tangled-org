package main

import (
	"context"
	"encoding/pem"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"sync/atomic"
	"testing"
)

type countingListener struct {
	net.Listener
	accepted atomic.Int32
}

func (l *countingListener) Accept() (net.Conn, error) {
	conn, err := l.Listener.Accept()
	if err == nil {
		l.accepted.Add(1)
	}
	return conn, err
}

// a dial counts even when tls or http never start
func countingTLSServer(t *testing.T, h http.Handler) (*httptest.Server, *countingListener) {
	t.Helper()
	srv := httptest.NewUnstartedServer(h)
	ln := &countingListener{Listener: srv.Listener}
	srv.Listener = ln
	srv.StartTLS()
	t.Cleanup(srv.Close)
	return srv, ln
}

// every httptest tls server shares one certificate
func gitForTLSServer(t *testing.T, srv *httptest.Server) {
	t.Helper()
	if _, err := exec.LookPath("git"); err != nil {
		t.Skip("git not available")
	}
	ca := filepath.Join(t.TempDir(), "ca.pem")
	if err := os.WriteFile(ca, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: srv.Certificate().Raw}), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Setenv("GIT_SSL_CAINFO", ca)
	t.Setenv("GIT_CONFIG_GLOBAL", os.DevNull)
	t.Setenv("GIT_CONFIG_NOSYSTEM", "1")
	t.Setenv("GIT_TERMINAL_PROMPT", "0")
	for _, proxy := range []string{"http_proxy", "https_proxy", "HTTPS_PROXY", "ALL_PROXY", "all_proxy"} {
		t.Setenv(proxy, "")
	}
	t.Setenv("no_proxy", "*")
	t.Setenv("NO_PROXY", "*")
}

var limpetMain = []indexBranch{{Name: "main", Version: objectID(sha1Oid)}}

func TestFetchRepoDoesNotFollowAKnotRedirectToAnInternalHost(t *testing.T) {
	internal, internalConns := countingTLSServer(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "internal only", http.StatusForbidden)
	}))
	var knotRequests atomic.Int32
	knot, knotConns := countingTLSServer(t, http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		knotRequests.Add(1)
		http.Redirect(w, r, internal.URL+"/internal/info/refs?service=git-upload-pack", http.StatusFound)
	}))
	gitForTLSServer(t, knot)

	err := fetchRepo(context.Background(), filepath.Join(t.TempDir(), "limpet.git"), knot.URL+"/did:plc:limpet", limpetMain, false)

	if n := internalConns.accepted.Load(); n != 0 {
		t.Fatalf("git followed the knot's redirect to the internal host %s: %d connections (fetch err: %v)", internal.URL, n, err)
	}
	if knotConns.accepted.Load() > 0 && knotRequests.Load() == 0 {
		t.Fatalf("git reached the knot but sent no request, so the test's tls trust is broken: %v", err)
	}
}

func TestFetchRepoNeverDialsALoopbackKnot(t *testing.T) {
	knot, conns := countingTLSServer(t, http.NotFoundHandler())
	gitForTLSServer(t, knot)

	err := fetchRepo(context.Background(), filepath.Join(t.TempDir(), "limpet.git"), knot.URL+"/did:plc:limpet", limpetMain, false)

	if n := conns.accepted.Load(); n != 0 {
		t.Fatalf("a knot url from a did doc reached the loopback host %s: %d connections (fetch err: %v)", knot.URL, n, err)
	}
}
