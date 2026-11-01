//go:build linux

package microvm

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"time"
	"unicode"

	"tangled.org/core/spindle/observability"
	"tangled.org/core/spindle/quota"
)

func sanitizeExternalText(value string) string {
	value = redactURLsInText(value)
	const maxRunes = 256
	var b strings.Builder
	count := 0
	for _, r := range value {
		if count == maxRunes {
			b.WriteString("…")
			break
		}
		if unicode.IsControl(r) {
			b.WriteRune('�')
		} else {
			b.WriteRune(r)
		}
		count++
	}
	return b.String()
}

var urlInTextRe = regexp.MustCompile(`[a-zA-Z][a-zA-Z0-9+.-]*://[^\s"'<>]+`)

func redactURLsInText(value string) string {
	return urlInTextRe.ReplaceAllStringFunc(value, redactURLToken)
}

func redactURLToken(raw string) string {
	trimmed := strings.TrimRight(raw, `.,;:!?)]}"'`)
	suffix := raw[len(trimmed):]
	parsed, err := url.Parse(trimmed)
	if err != nil {
		scheme, _, _ := strings.Cut(trimmed, "://")
		return scheme + "://REDACTED" + suffix
	}
	if parsed.User != nil {
		parsed.User = url.User("REDACTED")
	}
	parsed.RawQuery = ""
	parsed.ForceQuery = false
	parsed.Fragment = ""
	parsed.RawFragment = ""
	return parsed.String() + suffix
}

type redactingError struct{ err error }

func (e redactingError) Error() string { return redactURLsInText(e.err.Error()) }
func (e redactingError) Unwrap() error { return e.err }

type stagedNarVerifier interface {
	Verify(context.Context, string, string, []string, bool) error
}

type execStagedNarVerifier struct{}

func (execStagedNarVerifier) Verify(ctx context.Context, stagingDir, storePath string, trustedPublicKeys []string, requireSigned bool) error {
	if requireSigned && len(trustedPublicKeys) == 0 {
		return errors.New("no trusted public keys configured for signed cache uploads")
	}
	fromURL := url.URL{Scheme: "file", Path: stagingDir}
	args := []string{
		"store", "verify",
		"--store", fromURL.String(),
	}
	if requireSigned {
		args = append(args, "--sigs-needed", "1")
	} else {
		args = append(args, "--no-trust")
	}
	if len(trustedPublicKeys) > 0 {
		args = append(args, "--option", "trusted-public-keys", strings.Join(trustedPublicKeys, " "))
	}
	args = append(args, storePath)
	return (execRunner{}).Run(ctx, "nix", args...)
}

type stagedNar struct {
	size          int64
	reservationID string
}

type stagingWrapper struct {
	backend              SubstituterUploadBackend
	stagingDir           string
	quotaStore           quota.ReservationStore
	ownerDID             string
	repoDID              string
	uploadURL            string
	logger               *slog.Logger
	metrics              *observability.Metrics
	stageMu              sync.Mutex
	stagedNARs           map[string]stagedNar
	skippedNARs          map[string]bool
	stagedBytes          int64
	maxStagedBytes       int64
	maxStagedObjects     int
	verifier             stagedNarVerifier
	trustedPublicKeys    []string
	requireSignedUploads bool
	mu                   sync.Mutex
	pendingReleases      []string
	pendingCommits       []string
}

// gc frees by store path, and the quota row needs one to give bytes back
type storePathRecorder interface {
	RecordNixStorePath(ctx context.Context, repoDID, key, storePath string) error
}

func NewStagingWrapper(backend SubstituterUploadBackend, stagingDir string, quotaStore quota.ReservationStore, ownerDID, repoDID string, uploadURL string, logger *slog.Logger, metrics *observability.Metrics) SubstituterUploadBackend {
	return &stagingWrapper{
		backend:          backend,
		stagingDir:       stagingDir,
		quotaStore:       quotaStore,
		ownerDID:         ownerDID,
		repoDID:          repoDID,
		uploadURL:        uploadURL,
		logger:           logger,
		metrics:          metrics,
		stagedNARs:       make(map[string]stagedNar),
		skippedNARs:      make(map[string]bool),
		maxStagedBytes:   5120 << 20,
		maxStagedObjects: 1024,
	}
}

func (s *stagingWrapper) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	cleanupErr := s.cleanupPending()

	relPath, err := normalizeUploadCachePath(r.URL.Path)
	if err != nil {
		s.logger.Warn("refusing upload cache request with unsafe path", "path", sanitizeExternalText(r.URL.Path), "error", err)
		http.Error(w, "invalid path", http.StatusBadRequest)
		return
	}
	if cleanupErr != nil && r.Method == http.MethodPut {
		s.logger.Warn("cache upload blocked while quota lifecycle updates remain pending", "error", cleanupErr)
		http.Error(w, "quota lifecycle update pending", http.StatusServiceUnavailable)
		return
	}

	if (r.Method == http.MethodGet || r.Method == http.MethodHead) && r.URL.RawQuery == "" {
		if relPath == "nix-cache-info" {
			serveUploadCacheInfo(w, r)
			return
		}
		if isNarinfoObjectPath(relPath) {
			s.backend.ServeHTTP(w, r)
			return
		}
		if isNarObjectPath(relPath) {
			http.NotFound(w, r)
			return
		}
	}
	if r.Method != http.MethodPut {
		w.Header().Set("Allow", http.MethodPut)
		http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
		return
	}
	if r.URL.RawQuery != "" || (!isNarObjectPath(relPath) && !isNarinfoObjectPath(relPath)) {
		http.NotFound(w, r)
		return
	}

	s.stageMu.Lock()
	defer s.stageMu.Unlock()

	if isNarObjectPath(relPath) {
		s.handlePutNar(w, r, relPath)
		return
	}

	if isNarinfoObjectPath(relPath) {
		s.handlePutNarinfo(w, r, relPath)
		return
	}

	http.Error(w, "not found", http.StatusNotFound)
}

func (s *stagingWrapper) handlePutNar(w http.ResponseWriter, r *http.Request, relPath string) {
	name := strings.TrimPrefix(relPath, "nar/")
	dst, err := s.stagingObjectPath(relPath)
	if err != nil {
		s.logger.Warn("refusing nar upload with unsafe path", "name", sanitizeExternalText(name), "error", err)
		http.Error(w, "invalid nar path", http.StatusBadRequest)
		return
	}

	old, replacing := s.stagedNARs[dst]
	if replacing && old.reservationID != "" && r.ContentLength == old.size {
		w.WriteHeader(http.StatusOK)
		return
	}
	if !replacing && !s.skippedNARs[relPath] && len(s.stagedNARs)+len(s.skippedNARs) >= s.maxStagedObjects {
		http.Error(w, "workflow staging object limit reached", http.StatusTooManyRequests)
		return
	}
	remaining := s.maxStagedBytes - (s.stagedBytes - old.size)
	if remaining <= 0 || r.ContentLength > remaining {
		http.Error(w, "workflow staging limit reached", http.StatusRequestEntityTooLarge)
		return
	}
	if r.ContentLength <= 0 {
		http.Error(w, "nar upload requires a positive Content-Length", http.StatusLengthRequired)
		return
	}
	if replacing && old.reservationID != "" {
		http.Error(w, "nar is already staged", http.StatusConflict)
		return
	}
	if replacing {
		delete(s.stagedNARs, dst)
		s.stagedBytes -= old.size
	}

	// attic charges at the narinfo instead, so nothing is reserved here
	_, usesAttic := s.backend.(*atticUploadBackend)
	reservationID := ""
	if s.quotaStore != nil && !usesAttic {
		reservation, reserveErr := s.quotaStore.Reserve(r.Context(), quota.ReserveRequest{
			Kind: quota.KindNixCache,
			Key:  relPath,
			Identity: quota.Identity{
				OwnerDID: s.ownerDID,
				RepoDID:  s.repoDID,
			},
			Resources: quota.Resources{
				quota.ResourceCacheStorageBytes: r.ContentLength,
			},
		})
		if reserveErr != nil {
			s.logger.Error("quota reservation failed", "error", reserveErr)
			http.Error(w, "quota reservation error", http.StatusInternalServerError)
			return
		}
		if s.metrics != nil {
			s.metrics.RecordQuotaDecision(string(quota.KindNixCache), quota.ResourceCacheStorageBytes, reservation.Allowed, reservation.Temporary, reservation.Reason)
		}
		if !reservation.Allowed {
			s.skippedNARs[relPath] = true
			w.WriteHeader(http.StatusOK)
			return
		}
		reservationID = reservation.ID
	}
	r.Body = http.MaxBytesReader(w, r.Body, r.ContentLength)

	var copyErr error
	written, err := writeFileAtomic(dst, ".tmp-nar", func(f *os.File) (int64, error) {
		n, err := io.Copy(f, r.Body)
		copyErr = err
		return n, err
	})
	if err != nil {
		s.releaseOrTrack(reservationID)
		s.logger.Warn("stage nar upload failed", "name", sanitizeExternalText(name), "error", err)
		var maxErr *http.MaxBytesError
		if errors.As(err, &maxErr) {
			http.Error(w, "nar too large", http.StatusRequestEntityTooLarge)
			return
		}
		if copyErr != nil {
			http.Error(w, "upload failed", http.StatusBadRequest)
			return
		}
		http.Error(w, "internal error", http.StatusInternalServerError)
		return
	}
	if written != r.ContentLength {
		_ = os.Remove(dst)
		s.releaseOrTrack(reservationID)
		http.Error(w, "nar length does not match Content-Length", http.StatusBadRequest)
		return
	}
	s.stagedBytes += written
	s.stagedNARs[dst] = stagedNar{size: written, reservationID: reservationID}
	delete(s.skippedNARs, relPath)

	s.logger.Debug("staged nar", "name", sanitizeExternalText(name), "bytes", written)
	w.WriteHeader(http.StatusOK)
}

func canonicalNarKey(raw string) (string, error) {
	key := strings.TrimPrefix(raw, "/")
	if strings.Contains(key, "..") || !isNarObjectPath(key) {
		return "", fmt.Errorf("invalid nar URL %q", raw)
	}
	return key, nil
}

// the guest still gets a 200 and can't tell the path was dropped
func (s *stagingWrapper) skipNarinfo(w http.ResponseWriter, narPath, dst, narKey string) {
	s.removeStagedNar(narPath)
	_ = os.Remove(dst)
	s.skippedNARs[narKey] = true
	w.WriteHeader(http.StatusOK)
}

func (s *stagingWrapper) handlePutNarinfo(w http.ResponseWriter, r *http.Request, relPath string) {
	body, err := io.ReadAll(io.LimitReader(r.Body, maxNarinfoSize+1))
	if err != nil {
		s.logger.Warn("read narinfo body failed", "path", sanitizeExternalText(relPath), "error", err)
		http.Error(w, "upload failed", http.StatusBadRequest)
		return
	}
	if len(body) > maxNarinfoSize {
		s.logger.Warn("narinfo body exceeds maximum size", "path", sanitizeExternalText(relPath), "bytes", len(body))
		http.Error(w, "narinfo too large", http.StatusBadRequest)
		return
	}

	info, err := parseNarinfo(bytes.NewReader(body))
	if err != nil {
		s.logger.Warn("refusing narinfo upload with invalid body", "path", sanitizeExternalText(relPath), "error", sanitizeExternalText(err.Error()))
		http.Error(w, "invalid narinfo", http.StatusBadRequest)
		return
	}
	storePathHash, _, err := parseStorePath(info.StorePath)
	if err != nil {
		s.logger.Warn("refusing narinfo upload with invalid store path", "path", sanitizeExternalText(relPath), "store_path", sanitizeExternalText(info.StorePath), "error", err)
		http.Error(w, "invalid StorePath", http.StatusBadRequest)
		return
	}
	fileHash := strings.TrimSuffix(filepath.Base(relPath), ".narinfo")
	if fileHash != storePathHash {
		s.logger.Warn("refusing narinfo upload with mismatched filename hash", "path", sanitizeExternalText(relPath), "store_path", sanitizeExternalText(info.StorePath))
		http.Error(w, "narinfo filename does not match StorePath hash", http.StatusBadRequest)
		return
	}
	narKey, err := canonicalNarKey(info.URL)
	if err != nil {
		s.logger.Warn("narinfo references invalid nar URL", "path", sanitizeExternalText(relPath), "url", sanitizeExternalText(info.URL), "error", sanitizeExternalText(err.Error()))
		http.Error(w, "invalid nar URL", http.StatusBadRequest)
		return
	}

	if s.skippedNARs[narKey] {
		delete(s.skippedNARs, narKey)
		w.WriteHeader(http.StatusOK)
		return
	}

	narPath, err := s.stagingObjectPath(narKey)
	if err != nil {
		s.logger.Warn("narinfo references unsafe nar URL", "path", sanitizeExternalText(relPath), "url", sanitizeExternalText(info.URL), "error", err)
		http.Error(w, "invalid nar URL", http.StatusBadRequest)
		return
	}
	narFi, err := os.Stat(narPath)
	if err != nil {
		s.logger.Warn("narinfo references missing nar", "path", sanitizeExternalText(relPath), "url", sanitizeExternalText(info.URL), "error", err)
		http.Error(w, "referenced nar does not exist", http.StatusBadRequest)
		return
	}
	narSize := narFi.Size()
	staged := s.stagedNARs[narPath]
	if staged.size != narSize {
		s.abortCleanup(staged.reservationID, narPath, "")
		http.Error(w, "staged nar size mismatch", http.StatusBadRequest)
		return
	}
	if info.NarSize > s.maxStagedBytes {
		s.abortCleanup(staged.reservationID, narPath, "")
		http.Error(w, "nar too large", http.StatusRequestEntityTooLarge)
		return
	}

	dst, err := s.stagingObjectPath(relPath)
	if err != nil {
		s.logger.Warn("refusing narinfo upload with unsafe path", "path", sanitizeExternalText(relPath), "error", err)
		s.abortCleanup(staged.reservationID, narPath, "")
		http.Error(w, "invalid path", http.StatusBadRequest)
		return
	}
	if _, err := writeNarinfoFile(dst, body); err != nil {
		s.logger.Warn("stage narinfo upload failed", "path", sanitizeExternalText(relPath), "error", err)
		s.abortCleanup(staged.reservationID, narPath, dst)
		http.Error(w, "internal error", http.StatusInternalServerError)
		return
	}
	if s.verifier != nil {
		if err := s.verifier.Verify(r.Context(), s.stagingDir, info.StorePath, s.trustedPublicKeys, s.requireSignedUploads); err != nil {
			s.logger.Warn("refusing untrusted cache upload", "store_path", sanitizeExternalText(info.StorePath), "error", sanitizeExternalText(err.Error()))
			s.abortCleanup(staged.reservationID, narPath, dst)
			http.Error(w, "cache object failed integrity or signature verification", http.StatusBadRequest)
			return
		}
	}

	atticBackend, usesAttic := s.backend.(*atticUploadBackend)
	chargedBytes := narSize
	if usesAttic {
		// charge NarSize because attic stores the raw nar, not the compressed upload
		chargedBytes = info.NarSize
	}

	if s.quotaStore != nil && usesAttic && len(info.References) > quota.MaxNixReferences {
		s.logger.Warn("not caching a path with too many references",
			"store_path", sanitizeExternalText(info.StorePath), "references", len(info.References), "max", quota.MaxNixReferences)
		s.skipNarinfo(w, narPath, dst, narKey)
		return
	}

	if usesAttic && !atticBackend.admit(info.NarSize) {
		s.skipNarinfo(w, narPath, dst, narKey)
		return
	}

	if s.quotaStore != nil && staged.reservationID == "" {
		req := quota.ReserveRequest{
			Kind: quota.KindNixCache,
			Key:  narKey,
			Identity: quota.Identity{
				OwnerDID: s.ownerDID,
				RepoDID:  s.repoDID,
			},
			Resources: quota.Resources{
				quota.ResourceCacheStorageBytes: chargedBytes,
			},
		}
		if usesAttic {
			req.Key = quota.NixCacheKey(atticBackend.cache, storePathHash)
			req.NixObject = &quota.NixObject{
				Cache:      atticBackend.cache,
				StoreHash:  storePathHash,
				StorePath:  info.StorePath,
				NarSize:    info.NarSize,
				References: info.References,
			}
		}
		reservation, reserveErr := s.quotaStore.Reserve(r.Context(), req)
		if reserveErr != nil {
			s.logger.Error("quota reservation failed", "error", reserveErr)
			_ = os.Remove(dst)
			http.Error(w, "quota reservation error", http.StatusServiceUnavailable)
			return
		}
		if s.metrics != nil {
			s.metrics.RecordQuotaDecision(string(quota.KindNixCache), quota.ResourceCacheStorageBytes, reservation.Allowed, reservation.Temporary, reservation.Reason)
		}
		if !reservation.Allowed {
			s.logger.Warn("not caching a path over its cache quota",
				"store_path", sanitizeExternalText(info.StorePath), "bytes", chargedBytes, "reason", reservation.Reason)
			s.skipNarinfo(w, narPath, dst, narKey)
			return
		}
		staged.reservationID = reservation.ID
		s.stagedNARs[narPath] = staged
	}

	backendName := "http"
	switch s.backend.(type) {
	case *NixStoreUploadBackend:
		backendName = "nix_store"
	case *atticUploadBackend:
		backendName = "attic"
	}
	resID := quota.Reservation{ID: staged.reservationID, Allowed: true}
	metrics := s.metrics

	nixBackend, usesNixStore := s.backend.(*NixStoreUploadBackend)
	var fNar *os.File
	if !usesNixStore {
		fNar, err = os.Open(narPath)
		if err != nil {
			s.logger.Warn("open staged nar failed", "path", narPath, "error", err)
			s.abortCleanup(resID.ID, narPath, dst)
			http.Error(w, "internal error", http.StatusInternalServerError)
			return
		}
		defer fNar.Close()
	}

	if s.quotaStore != nil {
		if err := s.quotaStore.BeginCommit(r.Context(), resID.ID); err != nil {
			s.logger.Error("quota publishing transition failed", "error", err)
			s.releaseOrTrack(resID.ID)
			staged.reservationID = ""
			s.stagedNARs[narPath] = staged
			_ = os.Remove(dst)
			http.Error(w, "quota commit failed", http.StatusServiceUnavailable)
			return
		}
	}

	var pubErr error
	var narPublished bool
	switch {
	case usesNixStore:
		pubErr = nixBackend.importStorePath(r.Context(), info.StorePath)
		narPublished = pubErr == nil
	case usesAttic:
		pubErr = atticBackend.publish(r.Context(), info, storePathHash, fNar)
		narPublished = pubErr == nil
	default:
		pubErr = s.publishHTTP(r.Context(), narKey, fNar, narSize)
		if pubErr == nil {
			narPublished = true
			pubErr = s.publishHTTP(r.Context(), relPath, bytes.NewReader(body), int64(len(body)))
		}
	}

	if pubErr != nil {
		s.logger.Warn("backend publish failed", "error", sanitizeExternalText(pubErr.Error()), "nar_published", narPublished)
		if narPublished || s.isUncertain(pubErr) {
			s.removeStagedNar(narPath)
			_ = os.Remove(dst)
			s.trackCommit(resID.ID)
		} else {
			s.abortCleanup(resID.ID, narPath, dst)
		}
		if metrics != nil {
			metrics.RecordCacheUpload(backendName, "failed")
			metrics.RecordCacheUploadBytes(backendName, "failed", narSize)
		}
		http.Error(w, "publish failed", http.StatusBadGateway)
		return
	}

	if s.quotaStore != nil {
		err = s.quotaStore.Commit(r.Context(), resID.ID)
		if err != nil {
			s.logger.Error("quota commit failed, retaining publishing reservation", "reservation_id", resID.ID, "error", err)
			s.trackCommit(resID.ID)
		} else if recorder, ok := s.quotaStore.(storePathRecorder); ok && !usesAttic {
			if err := recorder.RecordNixStorePath(r.Context(), s.repoDID, narKey, info.StorePath); err != nil {
				s.logger.Warn("recording the store path of a committed nar failed", "nar", sanitizeExternalText(narKey), "error", err)
			}
		}
	}

	s.removeStagedNar(narPath)
	_ = os.Remove(dst)

	if metrics != nil {
		metrics.RecordCacheUpload(backendName, "published")
		metrics.RecordCacheUploadBytes(backendName, "published", narSize)
	}

	w.WriteHeader(http.StatusOK)
}

func (s *stagingWrapper) publishHTTP(ctx context.Context, relPath string, body io.Reader, contentLength int64) error {
	targetURL, err := url.Parse(s.uploadURL)
	if err != nil {
		return err
	}

	u := *targetURL
	u.Path = strings.TrimSuffix(u.Path, "/") + "/" + relPath

	req, err := http.NewRequestWithContext(ctx, http.MethodPut, u.String(), body)
	if err != nil {
		return err
	}

	req.Header.Set("Content-Type", "application/octet-stream")
	if contentLength > 0 {
		req.ContentLength = contentLength
	}

	if targetURL.User != nil {
		password, _ := targetURL.User.Password()
		req.SetBasicAuth(targetURL.User.Username(), password)
	}

	client := &http.Client{
		Transport: proxyTransport,
	}

	resp, err := client.Do(req)
	if err != nil {
		return redactingError{err}
	}
	defer resp.Body.Close()

	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		respBody, _ := io.ReadAll(io.LimitReader(resp.Body, 1024))
		return publishStatusError{status: resp.StatusCode, body: sanitizeExternalText(string(respBody))}
	}

	return nil
}

type publishStatusError struct {
	status int
	body   string
}

func (e publishStatusError) Error() string {
	return fmt.Sprintf("upload destination returned status %d: %s", e.status, e.body)
}

func (s *stagingWrapper) isUncertain(err error) bool {
	if err == nil {
		return false
	}
	var statusErr publishStatusError
	if errors.As(err, &statusErr) {
		return statusErr.status >= 500
	}
	if errors.Is(err, context.DeadlineExceeded) || errors.Is(err, context.Canceled) {
		return true
	}
	var netErr net.Error
	if errors.As(err, &netErr) {
		return true
	}
	return false
}

func (s *stagingWrapper) stagingObjectPath(relPath string) (string, error) {
	if !isNarObjectPath(relPath) && !isNarinfoObjectPath(relPath) {
		return "", fmt.Errorf("invalid cache object path %q", sanitizeExternalText(relPath))
	}

	local, err := filepath.Localize(relPath)
	if err != nil {
		return "", fmt.Errorf("unsafe cache object path %q: %w", sanitizeExternalText(relPath), err)
	}

	return filepath.Join(s.stagingDir, local), nil
}

func (s *stagingWrapper) removeStagedNar(path string) {
	if staged, ok := s.stagedNARs[path]; ok {
		s.stagedBytes -= staged.size
		delete(s.stagedNARs, path)
	}
	_ = os.Remove(path)
}

func (s *stagingWrapper) abortCleanup(resID string, narPath, narinfoPath string) {
	if narPath != "" {
		s.removeStagedNar(narPath)
	}
	if narinfoPath != "" {
		_ = os.Remove(narinfoPath)
	}
	if resID != "" {
		s.releaseOrTrack(resID)
	}
}

func (s *stagingWrapper) trackCommit(resID string) {
	if resID == "" {
		return
	}
	s.mu.Lock()
	s.pendingCommits = append(s.pendingCommits, resID)
	s.mu.Unlock()
}

func (s *stagingWrapper) releaseOrTrack(resID string) {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	s.releaseOrTrackWithin(ctx, resID)
}

func (s *stagingWrapper) releaseOrTrackWithin(ctx context.Context, resID string) {
	if resID == "" || s.quotaStore == nil {
		return
	}
	err := s.quotaStore.Release(ctx, resID)
	if err != nil {
		s.logger.Error("quota reservation release failed", "reservation_id", resID, "error", err)
		s.mu.Lock()
		s.pendingReleases = append(s.pendingReleases, resID)
		s.mu.Unlock()
	}
}

func (s *stagingWrapper) cleanupPending() error {
	if s.quotaStore == nil {
		return nil
	}
	s.mu.Lock()
	if len(s.pendingCommits) == 0 && len(s.pendingReleases) == 0 {
		s.mu.Unlock()
		return nil
	}
	commits := s.pendingCommits
	releases := s.pendingReleases
	s.pendingCommits = nil
	s.pendingReleases = nil
	s.mu.Unlock()

	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()

	var failedCommits []string
	for _, id := range commits {
		if err := s.quotaStore.Commit(ctx, id); err != nil {
			s.logger.Warn("quota commit retry failed", "reservation_id", id, "error", err)
			failedCommits = append(failedCommits, id)
		} else {
			s.logger.Info("quota commit retry succeeded", "reservation_id", id)
		}
	}

	var failedReleases []string
	for _, id := range releases {
		if err := s.quotaStore.Release(ctx, id); err != nil {
			s.logger.Warn("quota reservation release retry failed", "reservation_id", id, "error", err)
			failedReleases = append(failedReleases, id)
		} else {
			s.logger.Info("quota reservation release retry succeeded", "reservation_id", id)
		}
	}

	s.mu.Lock()
	s.pendingCommits = append(s.pendingCommits, failedCommits...)
	s.pendingReleases = append(s.pendingReleases, failedReleases...)
	s.mu.Unlock()

	var errs []error
	if len(failedCommits) > 0 {
		errs = append(errs, fmt.Errorf("%d quota commits remain pending", len(failedCommits)))
	}
	if len(failedReleases) > 0 {
		errs = append(errs, fmt.Errorf("%d quota releases remain pending", len(failedReleases)))
	}
	return errors.Join(errs...)
}

func (s *stagingWrapper) Close() error {
	s.stageMu.Lock()
	staged := s.stagedNARs
	s.stagedNARs = make(map[string]stagedNar)
	s.stagedBytes = 0
	s.stageMu.Unlock()

	releaseCtx, cancelRelease := context.WithTimeout(context.Background(), 5*time.Second)
	for _, nar := range staged {
		s.releaseOrTrackWithin(releaseCtx, nar.reservationID)
	}
	cancelRelease()

	cleanupErr := s.cleanupPending()
	removeErr := os.RemoveAll(s.stagingDir)
	backendErr := s.backend.Close()
	return errors.Join(cleanupErr, removeErr, backendErr)
}
