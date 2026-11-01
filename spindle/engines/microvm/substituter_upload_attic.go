//go:build linux

package microvm

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"net/http"

	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/nixcache"
)

type atticUploadBackend struct {
	client    *nixcache.Client
	cache     string
	pushToken string
	exists    http.RoundTripper
	logger    *slog.Logger
}

func newAtticUploadBackend(atticURL string, grant *models.NixCacheGrant, operatorUpstreams []SubstituterUpstream, logger *slog.Logger) *atticUploadBackend {
	return &atticUploadBackend{
		client:    &nixcache.Client{BaseURL: atticURL, HTTP: &http.Client{Transport: proxyTransport}},
		cache:     grant.Cache,
		pushToken: grant.PushToken,
		exists:    newNarinfoExistenceTransport(operatorUpstreams, logger),
		logger:    logger,
	}
}

func (b *atticUploadBackend) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	if !isNarinfoExistenceCheck(r) {
		http.NotFound(w, r)
		return
	}
	serveNarinfoExistence(w, r, b.exists, b.logger)
}

func (b *atticUploadBackend) Close() error { return nil }

func (b *atticUploadBackend) publish(ctx context.Context, info *narinfo, storePathHash string, nar io.Reader) error {
	upload := nixcache.NarInfo{
		Cache:         b.cache,
		StorePathHash: storePathHash,
		StorePath:     info.StorePath,
		References:    info.References,
		CA:            info.CA,
		NarHash:       info.NarHash,
		NarSize:       info.NarSize,
	}
	if info.Deriver != "unknown-deriver" {
		upload.Deriver = info.Deriver
	}
	err := b.client.UploadStaged(ctx, b.pushToken, upload, info.Compression, nar)
	var atticErr *nixcache.Error
	if errors.As(err, &atticErr) {
		return publishStatusError{status: atticErr.Status, body: sanitizeExternalText(atticErr.Message)}
	}
	return err
}
