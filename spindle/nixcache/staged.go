package nixcache

import (
	"compress/bzip2"
	"compress/gzip"
	"context"
	"fmt"
	"io"

	"github.com/klauspost/compress/zstd"
)

// UploadStaged reads an empty compression as bzip2, the way nix stages them
func (c *Client) UploadStaged(ctx context.Context, token string, info NarInfo, compression string, nar io.Reader) error {
	raw, err := decompress(nar, compression)
	if err != nil {
		return err
	}
	defer raw.Close()
	return c.UploadPath(ctx, token, info, &boundedNar{r: raw, size: info.NarSize})
}

func decompress(r io.Reader, compression string) (io.ReadCloser, error) {
	switch compression {
	case "none":
		return io.NopCloser(r), nil
	case "gzip":
		return gzip.NewReader(r)
	case "bzip2", "":
		return io.NopCloser(bzip2.NewReader(r)), nil
	case "zstd":
		d, err := zstd.NewReader(r, zstd.WithDecoderConcurrency(1))
		if err != nil {
			return nil, err
		}
		return d.IOReadCloser(), nil
	}
	return nil, fmt.Errorf("unsupported nar compression %q", compression)
}

type boundedNar struct {
	r    io.Reader
	size int64
	read int64
}

func (b *boundedNar) Read(p []byte) (int, error) {
	n, err := b.r.Read(p)
	b.read += int64(n)
	if b.read > b.size {
		return n, fmt.Errorf("nar is larger than its NarSize %d", b.size)
	}
	return n, err
}
