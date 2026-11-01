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
	server := startAtticdWith(t, "")
	return server.client, server.key
}

type atticd struct {
	client *Client
	key    *rsa.PrivateKey
	bin    string
	config string
}

func startAtticdWith(t *testing.T, gcConfig string) atticd {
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
%s

[jwt.signing]
token-rs256-pubkey-base64 = %q
`, addr, addr, filepath.Join(dir, "server.db"), filepath.Join(dir, "storage"), gcConfig, base64.StdEncoding.EncodeToString(pubPEM))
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
	return atticd{client: &Client{BaseURL: "http://" + addr}, key: key, bin: bin, config: configPath}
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

	refs := make([]string, 20000)
	for i := range refs {
		refs[i] = fmt.Sprintf("%032d-dep", i)
	}
	hash := "0123456789abcdfghijklmnpqrsvwxyz"
	info := uploadTestPath(t, client, admin, cache, hash, "hello", "hello from the spindle", refs...)

	other := "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
	missing, err := client.MissingPaths(ctx, admin, cache, []string{hash, other})
	if err != nil {
		t.Fatalf("MissingPaths: %v", err)
	}
	if !slices.Equal(missing, []string{other}) {
		t.Errorf("missing = %v, want only %s", missing, other)
	}

	pull := mint(cache, Grant{Pull: true})
	if err := client.UploadPath(ctx, pull, info, bytes.NewReader(regularNar("hello from the spindle"))); !errors.Is(err, ErrForbidden) {
		t.Errorf("upload with a pull token = %v, want ErrForbidden", err)
	}
	elsewhere := mint("plc-someoneelse", Grant{Pull: true, Push: true, Delete: true})
	if _, err := client.MissingPaths(ctx, elsewhere, cache, []string{hash}); err == nil {
		t.Error("a token for another cache could query this one")
	}

	deleted, err := client.DeletePaths(ctx, admin, cache, []string{hash, other})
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

func uploadTestPath(t *testing.T, client *Client, token, cache, hash, name, contents string, references ...string) NarInfo {
	t.Helper()
	data := regularNar(contents)
	sum := sha256.Sum256(data)
	info := NarInfo{
		Cache:         cache,
		StorePathHash: hash,
		StorePath:     "/nix/store/" + hash + "-" + name,
		References:    references,
		NarHash:       "sha256:" + hex.EncodeToString(sum[:]),
		NarSize:       int64(len(data)),
	}
	if err := client.UploadPath(context.Background(), token, info, bytes.NewReader(data)); err != nil {
		t.Fatalf("UploadPath %s: %v", name, err)
	}
	return info
}

func TestAtticdKeepsPathsOfACacheWithRetentionZero(t *testing.T) {
	server := startAtticdWith(t, `default-retention-period = "1 second"`)
	client, ctx := server.client, context.Background()
	admin := func(cache string) string {
		t.Helper()
		token, err := MintToken(server.key, "test", cache, Grant{Pull: true, Push: true, Create: true, ConfigureCache: true, ConfigureRetention: true}, time.Now().Add(time.Hour))
		if err != nil {
			t.Fatal(err)
		}
		return token
	}
	const keptHash, lostHash = "0123456789abcdfghijklmnpqrsvwxyz", "1123456789abcdfghijklmnpqrsvwxyz"

	for cache, hash := range map[string]string{"plc-gcoff": keptHash, "plc-gcdefault": lostHash} {
		if err := client.CreateCache(ctx, admin(cache), cache); err != nil {
			t.Fatal(err)
		}
		if cache == "plc-gcoff" {
			if err := client.SetRetention(ctx, admin(cache), cache, 0); err != nil {
				t.Fatal(err)
			}
		}
		uploadTestPath(t, client, admin(cache), cache, hash, "gc", "old")
	}
	time.Sleep(3 * time.Second)

	out, err := exec.Command(server.bin, "-f", server.config, "--mode", "garbage-collector-once").CombinedOutput()
	if err != nil {
		t.Fatalf("garbage-collector-once: %v\n%s", err, out)
	}

	for cache, hash := range map[string]string{"plc-gcoff": keptHash, "plc-gcdefault": lostHash} {
		missing, err := client.MissingPaths(ctx, admin(cache), cache, []string{hash})
		if err != nil {
			t.Fatal(err)
		}
		if cache == "plc-gcoff" && len(missing) != 0 {
			t.Errorf("gc deleted the path from the cache with retention 0")
		}
		if cache == "plc-gcdefault" && len(missing) != 1 {
			t.Errorf("gc kept the path in the cache on the default retention; the control proves nothing")
		}
	}
}
