package cloudflare

import (
	"context"
	"crypto/md5"
	"encoding/hex"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"tangled.org/core/sitesd/config"
)

func TestBridgeSyncListPutDeleteAndAuth(t *testing.T) {
	objects := map[string][]byte{}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer local-token" {
			http.Error(w, "unauthorized", 401)
			return
		}
		switch r.Method {
		case http.MethodGet:
			prefix := r.URL.Query().Get("prefix")
			out := []bridgeObject{}
			for k, b := range objects {
				if strings.HasPrefix(k, prefix) {
					sum := md5.Sum(b)
					out = append(out, bridgeObject{Key: k, Size: int64(len(b)), ETag: hex.EncodeToString(sum[:])})
				}
			}
			_ = json.NewEncoder(w).Encode(out)
		case http.MethodPut:
			b, _ := io.ReadAll(r.Body)
			objects[r.URL.Query().Get("key")] = b
			if r.Header.Get("Content-Type") != "text/html; charset=utf-8" {
				t.Errorf("content type = %q", r.Header.Get("Content-Type"))
			}
			w.WriteHeader(http.StatusNoContent)
		case http.MethodDelete:
			delete(objects, r.URL.Query().Get("key"))
			w.WriteHeader(http.StatusNoContent)
		default:
			http.Error(w, "method", 405)
		}
	}))
	defer srv.Close()
	cl, err := New(&config.Config{Core: config.Core{Dev: true}, Cloudflare: config.Cloudflare{R2: config.R2Config{BridgeURL: srv.URL, BridgeToken: "local-token", Bucket: "tangled-sites"}}})
	if err != nil {
		t.Fatal(err)
	}
	if !cl.Enabled() {
		t.Fatal("configured bridge is disabled")
	}
	if err := cl.SyncFiles(context.Background(), "did:plc:x/r/", map[string][]byte{"index.html": []byte("<h1>x</h1>")}); err != nil {
		t.Fatal(err)
	}
	if string(objects["did:plc:x/r/index.html"]) != "<h1>x</h1>" {
		t.Fatal("put missing")
	}
	if err := cl.SyncFiles(context.Background(), "did:plc:x/r/", map[string][]byte{}); err != nil {
		t.Fatal(err)
	}
	if len(objects) != 0 {
		t.Fatal("orphan not deleted")
	}
}

func TestBridgeRequiresDevTokenURLAndSiteBucket(t *testing.T) {
	for _, tc := range []struct {
		name               string
		dev                bool
		url, token, bucket string
	}{
		{"prod", false, "http://bridge", "t", "tangled-sites"}, {"token", true, "http://bridge", "", "tangled-sites"}, {"bucket", true, "http://bridge", "t", "other"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			_, err := New(&config.Config{Core: config.Core{Dev: tc.dev}, Cloudflare: config.Cloudflare{R2: config.R2Config{BridgeURL: tc.url, BridgeToken: tc.token, Bucket: tc.bucket}}})
			if err == nil {
				t.Fatal("expected config rejection")
			}
		})
	}
}
