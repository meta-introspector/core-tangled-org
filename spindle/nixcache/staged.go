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
	if info.NarSize <= 0 {
		return fmt.Errorf("invalid NarSize %d", info.NarSize)
	}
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
	if len(p) == 0 {
		return 0, nil
	}
	n, err := b.r.Read(p[:min(int64(len(p)), b.size-b.read)])
	b.read += int64(n)
	if b.read < b.size {
		if err == io.EOF {
			err = io.ErrUnexpectedEOF
		}
		return n, err
	}

	// once the declared body length is sent, attic can reply before the reader returns an error
	if err == nil {
		var extra [1]byte
		if _, err = io.ReadFull(b.r, extra[:]); err == nil {
			return 0, fmt.Errorf("nar is larger than its NarSize %d", b.size)
		}
	}
	if err != io.EOF {
		return 0, err
	}
	return n, io.EOF
}
