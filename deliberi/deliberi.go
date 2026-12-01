package deliberi

import (
	"context"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"log/slog"
	"net"
	"net/http"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/go-chi/chi/v5"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/deliberi/analytics"
	"tangled.org/core/deliberi/config"
	deldb "tangled.org/core/deliberi/db"
	"tangled.org/core/deliberi/kv"
	"tangled.org/core/deliberi/mailer"
	delxrpc "tangled.org/core/deliberi/xrpc"
	"tangled.org/core/idresolver"
	"tangled.org/core/log"
	"tangled.org/core/repoident"
	"tangled.org/core/spindle/netguard"
	"tangled.org/core/xrpc/serviceauth"
)

const spaceNoticeQueue = 256

func Run(ctx context.Context, cfg *config.Config) error {
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()

	logger := log.FromContext(ctx)

	// listen before registering, because the mirror calls back to confirm
	ln, err := net.Listen("tcp", cfg.ListenAddr)
	if err != nil {
		return fmt.Errorf("listening for http: %w", err)
	}
	defer ln.Close()

	database, err := deldb.Make(ctx, cfg.DbPath)
	if err != nil {
		return fmt.Errorf("initializing db: %w", err)
	}

	resolver := idresolver.DefaultResolver(cfg.PlcUrl)

	events := analytics.New(cfg.Posthog, log.SubLogger(logger, "analytics"))
	defer events.Close()

	var emailKV kv.EmailKV
	if cfg.KvApiToken != "" && cfg.CloudflareAccountID != "" && cfg.KvNamespaceID != "" {
		emailKV = kv.NewClient(cfg.KvApiToken, cfg.CloudflareAccountID, cfg.KvNamespaceID,
			log.SubLogger(logger, "kv"))
	}

	bobbin := newBobbinClient(cfg.BobbinApiUrl)
	ingester := NewIngester(database, bobbin, cfg.JetstreamEndpoint, log.SubLogger(logger, "ingest"))
	ingester.analytics = events
	ingester.emailKV = emailKV
	ingestDone := make(chan struct{})
	go func() {
		defer close(ingestDone)
		if err := ingester.Run(ctx); err != nil {
			logger.Error("ingester stopped", "err", err)
			cancel()
		}
	}()

	sender := mailer.New(cfg.Resend, log.SubLogger(logger, "email"))
	dispatcher := NewDispatcher(database, sender, cfg.Resend, cfg.BaseURL, resolver, log.SubLogger(logger, "digest"), cfg.Dev)
	go dispatcher.Start(ctx)

	var signer *serviceauth.Signer
	if cfg.ServicePrivateKey != "" {
		signer, err = serviceauth.NewSigner(serviceauth.DidWeb(cfg.Hostname), cfg.ServicePrivateKey)
		if err != nil {
			return fmt.Errorf("loading service signing key: %w", err)
		}
	}

	serviceAuth := newServiceAuth(logger, resolver.Directory(), cfg.Hostname)
	x := &delxrpc.Xrpc{
		DB:          database,
		Config:      cfg,
		Logger:      log.SubLogger(logger, "xrpc"),
		ServiceAuth: serviceAuth,
		IdResolver:  resolver,
		PdsProbe:    delxrpc.NewPdsProbe(cfg.Dev),
		Sender:      sender,
		Invites:     NewInviteSync(database, bobbin, log.SubLogger(logger, "invites")),
		Analytics:   events,
		KV:          emailKV,
	}

	syncDone := make(chan struct{})
	if sync := newPrivateSyncFromConfig(cfg, signer, resolver.Directory(), ingester); sync != nil {
		notices := make(chan delxrpc.SpaceNotice, spaceNoticeQueue)
		sync.notices = notices
		sync.accountDeleted = x.AccountDeleted
		x.SpaceNotices = notices
		x.NotifyToken = sync.notifyToken
		go func() {
			defer close(syncDone)
			sync.Run(ctx)
		}()
	} else {
		close(syncDone)
	}

	srv := &http.Server{Handler: chiMount(x, signer)}
	go func() {
		logger.Info("starting http server", "addr", ln.Addr())
		if err := srv.Serve(ln); err != nil && err != http.ErrServerClosed {
			logger.Error("http server failed", "err", err)
			cancel()
		}
	}()

	logger.Info("startup complete")
	<-ctx.Done()
	logger.Info("received shutdown signal", "reason", ctx.Err())

	shutdownCtx, shutdownCancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer shutdownCancel()
	if err := srv.Shutdown(shutdownCtx); err != nil {
		logger.Error("http shutdown", "err", err)
	}
	<-ingestDone
	<-syncDone
	if err := database.Close(); err != nil {
		logger.Error("db close", "err", err)
	}
	logger.Info("shutdown complete")
	return nil
}

func newPrivateSyncFromConfig(cfg *config.Config, signer *serviceauth.Signer, dir identity.Directory, ing *Ingester) *privateSync {
	if signer == nil || cfg.MirrorUrl == "" || cfg.MirrorDid == "" || cfg.PocketUrl == "" {
		return nil
	}
	// knotHttp dials urls from untrusted repo did docs
	dialer := &net.Dialer{Timeout: 10 * time.Second}
	if !cfg.Dev {
		dialer.Control = netguard.RefuseSpecialPurposeAddrs
	}
	knotHttp := &http.Client{Timeout: 30 * time.Second, Transport: &http.Transport{DialContext: dialer.DialContext}}
	plain := &http.Client{Timeout: 30 * time.Second}

	mirror := newMirrorClient(cfg.MirrorUrl, syntax.DID(cfg.MirrorDid), signer, dir, plain, knotHttp, repoident.SchemeFor(cfg.Dev))
	sync := newPrivateSync(ing, mirror, newPocketClient(cfg.PocketUrl, syntax.DID(cfg.PocketServiceDid), signer, plain))
	if cfg.NotifyEndpoint != "" {
		var token [32]byte
		rand.Read(token[:])
		input := org_tangled.SpaceRegisterNotify_Input{
			Endpoint: cfg.NotifyEndpoint,
			Token:    base64.RawURLEncoding.EncodeToString(token[:]),
		}
		sync.notifyToken = input.Token
		sync.registerNotify = func(ctx context.Context) (bool, error) {
			out, err := org_tangled.SpaceRegisterNotify(ctx, viaKnot{c: mirror}, &input)
			return err == nil && out.Created, err
		}
	}
	return sync
}

const deliberiService = "#tangled_deliberi"

func newServiceAuth(logger *slog.Logger, dir identity.Directory, hostname string) *serviceauth.ServiceAuth {
	did := serviceauth.DidWeb(hostname).String()
	return serviceauth.NewServiceAuth(logger, dir, did, did+deliberiService)
}

func chiMount(x *delxrpc.Xrpc, signer *serviceauth.Signer) http.Handler {
	mux := chi.NewRouter()
	doc := identity.DIDDocument{
		DID: serviceauth.DidWeb(x.Config.Hostname),
		Service: []identity.DocService{{
			ID:              deliberiService,
			Type:            "TangledDeliberi",
			ServiceEndpoint: "https://" + x.Config.Hostname,
		}},
	}
	if signer != nil {
		doc.VerificationMethod = signer.DIDDocument().VerificationMethod
	}
	mux.Get("/.well-known/did.json", func(w http.ResponseWriter, _ *http.Request) {
		w.Header().Set("Content-Type", "application/did+json")
		_ = json.NewEncoder(w).Encode(doc)
	})
	mux.Mount("/xrpc", x.Router())
	return mux
}
