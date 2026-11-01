package nixcache

import (
	"bytes"
	"context"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/x509"
	"encoding/base64"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"encoding/pem"
	"errors"
	"fmt"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
)

func startAtticd(t *testing.T) (*Client, *rsa.PrivateKey) {
	t.Helper()
	bin := os.Getenv("SPINDLE_TEST_ATTICD")
	if bin == "" {
		t.Skip("SPINDLE_TEST_ATTICD is not set")
	}

	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	addr := listener.Addr().String()
	listener.Close()

	key := testKey(t)
	der, err := x509.MarshalPKIXPublicKey(&key.PublicKey)
	if err != nil {
		t.Fatal(err)
	}
	pubPEM := pem.EncodeToMemory(&pem.Block{Type: "PUBLIC KEY", Bytes: der})

	dir := t.TempDir()
	config := fmt.Sprintf(`listen = %q
api-endpoint = "http://%s/"
require-proof-of-possession = true

[database]
url = "sqlite://%s?mode=rwc"

[storage]
type = "local"
path = %q

[chunking]
nar-size-threshold = 65536
min-size = 16384
avg-size = 65536
max-size = 262144

[compression]
type = "zstd"

[garbage-collection]
interval = "0 seconds"

[jwt.signing]
token-rs256-pubkey-base64 = %q
`, addr, addr, filepath.Join(dir, "server.db"), filepath.Join(dir, "storage"), base64.StdEncoding.EncodeToString(pubPEM))
	configPath := filepath.Join(dir, "server.toml")
	if err := os.WriteFile(configPath, []byte(config), 0o600); err != nil {
		t.Fatal(err)
	}

	var logs bytes.Buffer
	cmd := exec.Command(bin, "-f", configPath, "--mode", "monolithic")
	cmd.Stdout, cmd.Stderr = &logs, &logs
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		cmd.Process.Kill()
		cmd.Wait()
		if t.Failed() {
			t.Logf("atticd output:\n%s", logs.String())
		}
	})

	for deadline := time.Now().Add(30 * time.Second); ; time.Sleep(100 * time.Millisecond) {
		resp, err := http.Get("http://" + addr + "/")
		if err == nil {
			resp.Body.Close()
			break
		}
		if time.Now().After(deadline) {
			t.Fatalf("atticd did not come up: %v\n%s", err, logs.String())
		}
	}
	return &Client{BaseURL: "http://" + addr}, key
}

func regularNar(contents string) []byte {
	var b bytes.Buffer
	for _, s := range []string{"nix-archive-1", "(", "type", "regular", "contents", contents, ")"} {
		binary.Write(&b, binary.LittleEndian, uint64(len(s)))
		b.WriteString(s)
		b.Write(make([]byte, (8-len(s)%8)%8))
	}
	return b.Bytes()
}

func TestAtticdRetentionNeedsBothConfigureBits(t *testing.T) {
	client, key := startAtticd(t)
	ctx := context.Background()
	mint := func(g Grant) string {
		t.Helper()
		token, err := MintToken(key, "test", "plc-retention", g, time.Now().Add(time.Hour))
		if err != nil {
			t.Fatal(err)
		}
		return token
	}
	if err := client.CreateCache(ctx, mint(Grant{Pull: true, Create: true}), "plc-retention"); err != nil {
		t.Fatalf("CreateCache: %v", err)
	}

	for name, g := range map[string]Grant{
		"configure cache alone":     {ConfigureCache: true},
		"configure retention alone": {ConfigureRetention: true},
	} {
		if err := client.SetRetention(ctx, mint(g), "plc-retention", time.Hour); !errors.Is(err, ErrForbidden) {
			t.Errorf("SetRetention with %s = %v, want ErrForbidden", name, err)
		}
	}
	both := mint(Grant{ConfigureCache: true, ConfigureRetention: true})
	if err := client.SetRetention(ctx, both, "plc-retention", time.Hour); err != nil {
		t.Errorf("SetRetention with both bits: %v", err)
	}
}

func TestAtticdDeletePathsLimits(t *testing.T) {
	client, key := startAtticd(t)
	ctx := context.Background()
	token, err := MintToken(key, "test", "plc-limits", Grant{Pull: true, Create: true, Delete: true}, time.Now().Add(time.Hour))
	if err != nil {
		t.Fatal(err)
	}
	if err := client.CreateCache(ctx, token, "plc-limits"); err != nil {
		t.Fatalf("CreateCache: %v", err)
	}

	deleted, err := client.DeletePaths(ctx, token, "plc-limits", []string{"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"})
	if err != nil || len(deleted) != 0 {
		t.Errorf("DeletePaths of an unknown path = %v, %v; want nothing deleted", deleted, err)
	}

	body, err := json.Marshal(hashesRequest{"plc-limits", hashes(MaxHashesPerRequest + 1)})
	if err != nil {
		t.Fatal(err)
	}
	req, err := client.request(ctx, token, http.MethodPost, "/_api/v1/delete-paths", bytes.NewReader(body))
	if err != nil {
		t.Fatal(err)
	}
	req.Header.Set("Content-Type", "application/json")
	if err := client.do(req, nil); err == nil || !strings.Contains(err.Error(), "RequestError (status 400)") {
		t.Errorf("delete-paths with %d hashes = %v, want a 400 RequestError", MaxHashesPerRequest+1, err)
	}
}

func TestAtticd(t *testing.T) {
	client, key := startAtticd(t)
	ctx := context.Background()
	exp := time.Now().Add(time.Hour)
	mint := func(cache string, g Grant) string {
		t.Helper()
		token, err := MintToken(key, "test", cache, g, exp)
		if err != nil {
			t.Fatal(err)
		}
		return token
	}

	cache, err := CacheName("did:plc:z72i7hdynmk6r22z27h6tvur")
	if err != nil {
		t.Fatal(err)
	}
	admin := mint(cache, Grant{Pull: true, Push: true, Delete: true, Create: true, ConfigureCache: true, ConfigureRetention: true})

	for range 2 {
		if err := client.CreateCache(ctx, admin, cache); err != nil {
			t.Fatalf("CreateCache: %v", err)
		}
	}
	if err := client.SetRetention(ctx, admin, cache, 0); err != nil {
		t.Fatalf("SetRetention: %v", err)
	}
	pub, err := client.PublicKey(ctx, admin, cache)
	if err != nil {
		t.Fatalf("PublicKey: %v", err)
	}
	if !strings.HasPrefix(pub, cache+":") {
		t.Errorf("public key = %q, want it named %s", pub, cache)
	}

	data := regularNar("hello from the spindle")
	sum := sha256.Sum256(data)
	hash := "0123456789abcdfghijklmnpqrsvwxyz"
	info := NarInfo{
		Cache:         cache,
		StorePathHash: hash,
		StorePath:     "/nix/store/" + hash + "-hello",
		References:    []string{},
		NarHash:       "sha256:" + hex.EncodeToString(sum[:]),
		NarSize:       int64(len(data)),
	}
	if err := client.UploadPath(ctx, admin, info, bytes.NewReader(data)); err != nil {
		t.Fatalf("UploadPath: %v", err)
	}

	other := "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
	missing, err := client.MissingPaths(ctx, admin, cache, []string{hash, other})
	if err != nil {
		t.Fatalf("MissingPaths: %v", err)
	}
	if !slices.Equal(missing, []string{other}) {
		t.Errorf("missing = %v, want only %s", missing, other)
	}

	pull := mint(cache, Grant{Pull: true})
	if err := client.UploadPath(ctx, pull, info, bytes.NewReader(data)); !errors.Is(err, ErrForbidden) {
		t.Errorf("upload with a pull token = %v, want ErrForbidden", err)
	}
	elsewhere := mint("plc-someoneelse", Grant{Pull: true, Push: true, Delete: true})
	if _, err := client.MissingPaths(ctx, elsewhere, cache, []string{hash}); err == nil {
		t.Error("a token for another cache could query this one")
	}

	deleted, err := client.DeletePaths(ctx, admin, cache, []string{hash})
	if err != nil {
		t.Fatalf("DeletePaths: %v", err)
	}
	if !slices.Equal(deleted, []string{hash}) {
		t.Errorf("deleted = %v, want [%s]", deleted, hash)
	}
	missing, err = client.MissingPaths(ctx, admin, cache, []string{hash})
	if err != nil || !slices.Equal(missing, []string{hash}) {
		t.Errorf("after delete missing = %v, %v; want [%s]", missing, err, hash)
	}
}
