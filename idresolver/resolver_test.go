package idresolver

import (
	"context"
	"fmt"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
)

func fakePLC(t *testing.T, doc string) (url string, hits *atomic.Int32) {
	t.Helper()
	t.Setenv("IDRESOLVER_DEV", "1")
	hits = new(atomic.Int32)
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits.Add(1)
		fmt.Fprint(w, doc)
	}))
	t.Cleanup(srv.Close)
	return srv.URL, hits
}

func TestDocumentDirectoryServesAHandlelessDidFromCache(t *testing.T) {
	const did = "did:plc:repo"
	url, hits := fakePLC(t, `{"id":"`+did+`","alsoKnownAs":[],"service":[{"id":"#tangled_knot","type":"TangledKnot","serviceEndpoint":"https://knot.test"}]}`)
	dir := DocumentDirectory(url)

	for range 2 {
		ident, err := dir.LookupDID(context.Background(), syntax.DID(did))
		if err != nil {
			t.Fatal(err)
		}
		if got := ident.Services["tangled_knot"].URL; got != "https://knot.test" {
			t.Fatalf("knot service = %q, want the document's", got)
		}
	}
	if got := hits.Load(); got != 1 {
		t.Fatalf("plc hit %d times, want 1", got)
	}
	cache := dir.(*identity.CacheDirectory)
	if cache.InvalidHandleTTL < documentTTL {
		t.Fatalf("a handle-less identity goes stale after %v, want the %v document ttl", cache.InvalidHandleTTL, documentTTL)
	}
}

func TestDefaultResolverStillReverifiesAnInvalidHandleSoon(t *testing.T) {
	cache := DefaultResolver("http://plc.test").Directory().(*identity.CacheDirectory)
	if cache.InvalidHandleTTL > documentTTL/6 {
		t.Fatalf("invalid handle ttl = %v, want a short one so a fixed handle verifies soon", cache.InvalidHandleTTL)
	}
}
