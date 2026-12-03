package nixcache

import (
	"bytes"
	"compress/gzip"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"io"
	"net/http"
	"strings"
	"testing"
	"testing/iotest"
	"time"

	"github.com/klauspost/compress/zstd"
)

const stagedHash = "0123456789abcdfghijklmnpqrsvwxyz"

func zstdBytes(t *testing.T, data []byte) []byte {
	t.Helper()
	var buf bytes.Buffer
	w, err := zstd.NewWriter(&buf)
	if err != nil {
		t.Fatal(err)
	}
	w.Write(data)
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func gzipBytes(t *testing.T, data []byte) []byte {
	t.Helper()
	var buf bytes.Buffer
	w := gzip.NewWriter(&buf)
	w.Write(data)
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func stagedInfo(size int) NarInfo {
	return NarInfo{
		Cache:         "plc-abc",
		StorePathHash: stagedHash,
		StorePath:     "/nix/store/" + stagedHash + "-hello",
		References:    []string{"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-glibc", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-hello"},
		Deriver:       "cccccccccccccccccccccccccccccccc-hello.drv",
		CA:            "fixed:r:sha256:1b8m03r63zqhnjf7l5wnldhh7c134ap5vpj0850ymkq1iyzicy5s",
		NarHash:       "sha256:1b8m03r63zqhnjf7l5wnldhh7c134ap5vpj0850ymkq1iyzicy5s",
		NarSize:       int64(size),
	}
}

func TestUploadStagedSendsTheRawNar(t *testing.T) {
	raw := []byte("raw nar bytes!!")
	bzip2Nar, err := hex.DecodeString("425a68393141592653592a5e12d10000051180600032011ca020002201a3208069a68c46cd851a175778bb9229c2848152f09688")
	if err != nil {
		t.Fatal(err)
	}
	compressed := map[string][]byte{
		"zstd":  zstdBytes(t, raw),
		"gzip":  gzipBytes(t, raw),
		"none":  raw,
		"bzip2": bzip2Nar,
		"":      bzip2Nar,
	}
	for compression, staged := range compressed {
		t.Run(compression, func(t *testing.T) {
			c, rec := fakeAtticd(t, 200, `{"kind":"Deduplicated"}`)
			info := stagedInfo(len(raw))
			if err := c.UploadStaged(context.Background(), "tok", info, compression, bytes.NewReader(staged)); err != nil {
				t.Fatal(err)
			}
			rec.checkRequest(t, "PUT", "/_api/v1/upload-path")
			preamble, nar := splitUpload(t, rec)
			if !bytes.Equal(nar, raw) {
				t.Errorf("attic got %q, want the raw nar %q", nar, raw)
			}
			info.Sigs = []string{}
			want, _ := json.Marshal(info)
			sameJSON(t, preamble, string(want))
		})
	}
}

func TestUploadStagedRefusesUnsupportedCompression(t *testing.T) {
	c, rec := fakeAtticd(t, 200, "{}")
	if err := c.UploadStaged(context.Background(), "tok", stagedInfo(15), "xz", strings.NewReader("x")); err == nil {
		t.Fatal("upload succeeded")
	}
	if rec.method != "" {
		t.Fatalf("attic saw %s %s", rec.method, rec.path)
	}
}

func TestUploadStagedStopsANarLargerThanItsNarSize(t *testing.T) {
	raw := []byte("raw nar bytes!!")
	c, _ := fakeAtticd(t, 200, "{}")
	err := c.UploadStaged(context.Background(), "tok", stagedInfo(len(raw)-1), "zstd", bytes.NewReader(zstdBytes(t, raw)))
	if err == nil {
		t.Fatal("upload of a nar past its NarSize succeeded")
	}
}

func TestBoundedNarChecksEOFAcrossReads(t *testing.T) {
	for _, tc := range []struct {
		name string
		raw  string
		want string
		err  string
	}{
		{name: "exact", raw: "ab", want: "ab"},
		{name: "oversized", raw: "abc", want: "a", err: "nar is larger than its NarSize 2"},
		{name: "short", raw: "a", want: "a", err: "unexpected EOF"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			r := &boundedNar{r: iotest.OneByteReader(strings.NewReader(tc.raw)), size: 2}
			got, err := io.ReadAll(r)
			if string(got) != tc.want {
				t.Errorf("read %q, want %q", got, tc.want)
			}
			var message string
			if err != nil {
				message = err.Error()
			}
			if message != tc.err {
				t.Errorf("read error %q, want %q", message, tc.err)
			}
		})
	}
}

const nix32Alphabet = "0123456789abcdfghijklmnpqrsvwxyz"

func nix32(hash []byte) string {
	var out []byte
	for n := (len(hash)*8-1)/5 + 1; n > 0; n-- {
		b := (n - 1) * 5
		i, j := b/8, b%8
		c := hash[i] >> j
		if i+1 < len(hash) {
			c |= hash[i+1] << (8 - j)
		}
		out = append(out, nix32Alphabet[c&0x1f])
	}
	return string(out)
}

func TestAtticdStagedUploadIsReadableWithThePullToken(t *testing.T) {
	client, key := startAtticd(t)
	ctx := context.Background()
	cache, err := CacheName("did:plc:z72i7hdynmk6r22z27h6tvur")
	if err != nil {
		t.Fatal(err)
	}
	mint := func(g Grant) string {
		token, err := MintToken(key, "test", cache, g, time.Now().Add(time.Hour))
		if err != nil {
			t.Fatal(err)
		}
		return token
	}
	admin := mint(Grant{Pull: true, Push: true, Create: true, ConfigureCache: true, ConfigureRetention: true})
	if err := client.CreateCache(ctx, admin, cache); err != nil {
		t.Fatal(err)
	}

	raw := regularNar("hello from a guest")
	sum := sha256.Sum256(raw)
	info := stagedInfo(len(raw))
	info.Cache, info.References, info.Deriver, info.CA = cache, nil, "", ""
	info.NarHash = "sha256:" + nix32(sum[:])
	if err := client.UploadStaged(ctx, mint(Grant{Push: true}), info, "zstd", bytes.NewReader(zstdBytes(t, raw))); err != nil {
		t.Fatalf("UploadStaged: %v", err)
	}

	readURL, err := ReadURL(client.BaseURL, cache, mint(Grant{Pull: true}))
	if err != nil {
		t.Fatal(err)
	}
	resp, err := http.Get(readURL + "/" + stagedHash + ".narinfo")
	if err != nil {
		t.Fatal(err)
	}
	body, _ := io.ReadAll(resp.Body)
	resp.Body.Close()
	if resp.StatusCode != http.StatusOK || !strings.Contains(string(body), "StorePath: /nix/store/"+stagedHash+"-hello") {
		t.Fatalf("narinfo read with the pull token = %d %q", resp.StatusCode, body)
	}

	bare, err := http.Get(client.BaseURL + "/" + cache + "/" + stagedHash + ".narinfo")
	if err != nil {
		t.Fatal(err)
	}
	bare.Body.Close()
	if bare.StatusCode == http.StatusOK {
		t.Errorf("narinfo read without a token = %d", bare.StatusCode)
	}
}
