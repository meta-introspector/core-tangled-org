package sitesd

import (
	"context"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"log/slog"
	"net/http"
	"os"
	"path"
	"strings"
	"time"

	"github.com/bluesky-social/indigo/atproto/atcrypto"
	"github.com/bluesky-social/indigo/atproto/auth"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/appview/cache"
	"tangled.org/core/appview/models"
	"tangled.org/core/sitesd/cloudflare"
	"tangled.org/core/sitesd/config"
	"tangled.org/core/sitesd/reposync"
	"tangled.org/core/sitesd/sitefeed"
	"tangled.org/core/sitesd/sites"
	"tangled.org/core/sitesd/worker"
)

// Options are the runtime parameters of the site deploy executor, provided by
// the cmd/sitesd entrypoint (flags with env defaults).
type Options struct {
	Listen         string
	InternalListen string
	WorkerURL      string
	Audience       string
	Issuer         string
	KeyHex         string
	Knots          string
	RedisAddr      string
	Dev            bool
}

// Serve runs the sitesd daemon until ctx is canceled: it subscribes to the
// configured knot feeds and serves the deploy HTTP endpoints (the authed
// /xrpc deploySite and the internal /deploy trigger when InternalListen is set).
func Serve(ctx context.Context, logger *slog.Logger, opts Options) error {
	var subscribed int
	for _, knot := range strings.Split(opts.Knots, ",") {
		if strings.TrimSpace(knot) != "" {
			subscribed++
		}
	}
	if subscribed == 0 {
		return fmt.Errorf("no knot feeds configured (SITESD_KNOTS); push-triggered deploys would never run")
	}

	runCtx, cancel := context.WithCancel(ctx)
	defer cancel()

	key := opts.KeyHex
	if key == "" {
		key = os.Getenv("SITESD_PRIVATE_KEY")
	}
	priv, err := loadKey(key)
	if err != nil {
		return fmt.Errorf("loading P-256 key: %w", err)
	}

	cfg := &config.Config{
		Core: config.Core{Dev: opts.Dev},
		Cloudflare: config.Cloudflare{
			AccountId: os.Getenv("CLOUDFLARE_ACCOUNT_ID"),
			R2: config.R2Config{
				AccessKeyID:     os.Getenv("CLOUDFLARE_R2_ACCESS_KEY_ID"),
				SecretAccessKey: os.Getenv("CLOUDFLARE_R2_SECRET_ACCESS_KEY"),
				Bucket:          os.Getenv("CLOUDFLARE_R2_BUCKET"),
			},
		},
	}

	cf, err := cloudflare.New(cfg)
	if err != nil {
		return fmt.Errorf("building cloudflare client: %w", err)
	}

	wrk := worker.New(opts.WorkerURL, opts.Issuer, opts.Audience, priv)

	dir := identity.NewCacheDirectory(&identity.BaseDirectory{
		PLCURL:                 identity.DefaultPLCURL,
		SkipHandleVerification: true,
		HTTPClient:             http.Client{Timeout: 15 * time.Second},
	}, 1024, 5*time.Minute, 2*time.Minute, 10*time.Minute)

	var rdb *cache.Cache
	if opts.RedisAddr != "" {
		rdb = cache.New(opts.RedisAddr)
	}

	locks := reposync.New()
	feed := sitefeed.New(rdb, cfg, cf, wrk, locks, logger)
	for _, knot := range strings.Split(opts.Knots, ",") {
		knot = strings.TrimSpace(knot)
		if knot == "" {
			continue
		}
		feed.Subscribe(runCtx, knot)
	}

	mux := http.NewServeMux()
	srv := &server{
		cfg:      cfg,
		cf:       cf,
		wrk:      wrk,
		locks:    locks,
		logger:   logger,
		dir:      dir,
		audience: opts.Issuer,
		getCtx:   wrk.GetDeployContext,
		deploy:   sites.Deploy,
		record:   wrk.RecordDeploy,
	}
	mux.HandleFunc("POST /xrpc/org.tangled.temp.repo.deploySite", srv.handleDeploySite)
	mux.HandleFunc("GET /.well-known/did.json", srv.handleDidDoc(opts.Issuer, priv))
	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, _ *http.Request) {
		w.WriteHeader(http.StatusOK)
	})

	logger.Info("sitesd listening", "addr", opts.Listen, "worker", opts.WorkerURL, "did", opts.Issuer)
	httpServer := &http.Server{
		Addr:              opts.Listen,
		Handler:           mux,
		ReadHeaderTimeout: 10 * time.Second,
		WriteTimeout:      10 * time.Minute,
		IdleTimeout:       2 * time.Minute,
	}
	serveErr := make(chan error, 2)
	go func() {
		if err := httpServer.ListenAndServe(); err != nil && err != http.ErrServerClosed {
			serveErr <- fmt.Errorf("public server: %w", err)
		}
	}()

	var internalServer *http.Server
	if opts.InternalListen != "" {
		internalMux := http.NewServeMux()
		internalMux.HandleFunc("POST /deploy", srv.handleInternalDeploy)
		internalServer = &http.Server{
			Addr:              opts.InternalListen,
			Handler:           internalMux,
			ReadHeaderTimeout: 10 * time.Second,
			WriteTimeout:      10 * time.Minute,
			IdleTimeout:       2 * time.Minute,
		}
		go func() {
			logger.Info("internal deploy trigger listening", "addr", opts.InternalListen)
			if err := internalServer.ListenAndServe(); err != nil && err != http.ErrServerClosed {
				serveErr <- fmt.Errorf("internal server: %w", err)
			}
		}()
	}

	var serveErrVal error
	select {
	case err := <-serveErr:
		serveErrVal = err
		cancel()
	case <-runCtx.Done():
	}
	logger.Info("shutting down", "reason", runCtx.Err())
	shutdownCtx, shutdownCancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer shutdownCancel()
	if err := httpServer.Shutdown(shutdownCtx); err != nil {
		logger.Error("public server shutdown", "err", err)
	}
	if internalServer != nil {
		if err := internalServer.Shutdown(shutdownCtx); err != nil {
			logger.Error("internal server shutdown", "err", err)
		}
	}
	return serveErrVal
}

func loadKey(hexStr string) (*atcrypto.PrivateKeyP256, error) {
	if hexStr == "" {
		return nil, fmt.Errorf("no key provided: set SITESD_PRIVATE_KEY or -key (64 hex chars)")
	}
	raw, err := hex.DecodeString(strings.TrimSpace(hexStr))
	if err != nil {
		return nil, fmt.Errorf("decoding key hex: %w", err)
	}
	return atcrypto.ParsePrivateBytesP256(raw)
}

type server struct {
	cfg      *config.Config
	cf       *cloudflare.Client
	wrk      *worker.Client
	locks    *reposync.Registry
	logger   *slog.Logger
	dir      identity.Directory
	audience string

	getCtx func(context.Context, string) (*worker.DeployContext, error)
	deploy func(context.Context, *cloudflare.Client, *config.Config, *models.Repo, string, string) error
	record func(context.Context, *worker.DeployContext, string, string, string, string) error
}

type deployRequest struct {
	RepoDid string `json:"repoDid"`
}

func (s *server) authDid(ctx context.Context, r *http.Request) (syntax.DID, error) {
	token := strings.TrimPrefix(r.Header.Get("Authorization"), "Bearer ")
	nsid, err := syntax.ParseNSID(path.Base(r.URL.Path))
	if err != nil {
		return "", fmt.Errorf("deriving lexicon method: %w", err)
	}
	v := auth.ServiceAuthValidator{Audience: s.audience, Dir: s.dir}
	return v.Validate(ctx, token, &nsid)
}

func (s *server) handleDeploySite(w http.ResponseWriter, r *http.Request) {
	did, err := s.authDid(r.Context(), r)
	if err != nil {
		s.logger.Warn("deploy: signature verification failed", "err", err, "path", r.URL.Path)
		writeErr(w, http.StatusForbidden, "AuthError", "signature verification failed")
		return
	}

	var req deployRequest
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "InvalidRequest", "request body must be JSON")
		return
	}
	if req.RepoDid == "" {
		writeErr(w, http.StatusBadRequest, "InvalidRequest", "missing repoDid")
		return
	}

	ctx := r.Context()
	dc, err := s.getCtx(ctx, req.RepoDid)
	if err != nil {
		s.logger.Error("deploy: fetching context", "repo", req.RepoDid, "err", err)
		writeErr(w, http.StatusBadGateway, "WorkerUnavailable", err.Error())
		return
	}
	if dc == nil {
		writeErr(w, http.StatusNotFound, "SiteNotFound", "no site config or active claim for this repo")
		return
	}
	if dc.OwnerDid != did.String() {
		writeErr(w, http.StatusForbidden, "NotOwner", "only the repository owner can deploy")
		return
	}

	// WithoutCancel: a client disconnect or shutdown must not abort the R2 sync
	// mid-flight with no deploy recorded; runDeploy still bounds itself at 10m.
	status, deployErr := s.runDeploy(context.WithoutCancel(r.Context()), req.RepoDid)
	if deployErr != nil {
		s.logger.Error("deploy: failed", "repo", req.RepoDid, "err", deployErr)
		writeErr(w, http.StatusBadGateway, "DeployFailed", deployErr.Error())
		return
	}
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(http.StatusOK)
	json.NewEncoder(w).Encode(map[string]string{"status": status})
}

func (s *server) handleInternalDeploy(w http.ResponseWriter, r *http.Request) {
	var req deployRequest
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "InvalidRequest", "request body must be JSON")
		return
	}
	if req.RepoDid == "" {
		writeErr(w, http.StatusBadRequest, "InvalidRequest", "missing repoDid")
		return
	}

	status, deployErr := s.runDeploy(r.Context(), req.RepoDid)
	if deployErr != nil {
		s.logger.Error("internal deploy: failed", "repo", req.RepoDid, "err", deployErr)
		writeErr(w, http.StatusBadGateway, "DeployFailed", deployErr.Error())
		return
	}
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(http.StatusOK)
	json.NewEncoder(w).Encode(map[string]string{"status": status})
}

// runDeploy executes the config-change deploy for a repo and records its
// outcome. It reports failure when the history write cannot be recorded, so a
// caller can retry (the R2 sync is idempotent).
func (s *server) runDeploy(ctx context.Context, repoDid string) (string, error) {
	if !s.cf.Enabled() {
		return "", fmt.Errorf("cloudflare is not configured")
	}

	runCtx, cancel := context.WithTimeout(ctx, 10*time.Minute)
	defer cancel()

	dc, err := s.getCtx(runCtx, repoDid)
	if err != nil {
		return "", fmt.Errorf("fetching context: %w", err)
	}
	if dc == nil {
		return "", fmt.Errorf("no site config or active claim for this repo")
	}

	deploy := &models.SiteDeploy{
		RepoDid:   syntax.DID(dc.RepoDid),
		Branch:    dc.Branch,
		Dir:       dc.Dir,
		CommitSHA: "",
		Trigger:   models.SiteDeployTriggerConfigChange,
	}

	repo := &models.Repo{
		Did:     dc.OwnerDid,
		Name:    dc.Name,
		Rkey:    dc.Rkey,
		Knot:    dc.Knot,
		RepoDid: dc.RepoDid,
	}

	unlock := s.locks.Lock(dc.RepoDid)
	defer unlock()

	deployErr := s.deploy(runCtx, s.cf, s.cfg, repo, dc.Branch, dc.Dir)
	if deployErr != nil {
		deploy.Status = models.SiteDeployStatusFailure
		deploy.Error = deployErr.Error()
	} else {
		deploy.Status = models.SiteDeployStatusSuccess
	}

	if err := s.record(runCtx, dc, deploy.CommitSHA, string(deploy.Status), string(deploy.Trigger), deploy.Error); err != nil {
		return "", fmt.Errorf("deploy ran but recording history failed: %w", err)
	}
	if deployErr != nil {
		return string(deploy.Status), deployErr
	}
	return string(deploy.Status), nil
}

func (s *server) handleDidDoc(issuer string, priv *atcrypto.PrivateKeyP256) http.HandlerFunc {
	pub, err := priv.PublicKey()
	multibase := ""
	if err == nil {
		multibase = pub.Multibase()
	}
	doc := map[string]any{
		"id": issuer,
		"verificationMethod": []map[string]string{
			{
				"id":                 issuer + "#atproto",
				"type":               "Multikey",
				"controller":         issuer,
				"publicKeyMultibase": multibase,
			},
		},
	}
	return func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(doc)
	}
}

func writeErr(w http.ResponseWriter, status int, name, message string) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(map[string]string{"error": name, "message": message})
}
