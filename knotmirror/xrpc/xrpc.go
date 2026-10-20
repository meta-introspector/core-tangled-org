package xrpc

import (
	"database/sql"
	"encoding/json"
	"errors"
	"io"
	"log/slog"
	"net/http"
	"net/url"
	"time"

	"context"
	"github.com/bluesky-social/indigo/atproto/atclient"
	"github.com/bluesky-social/indigo/util/ssrf"
	"github.com/go-chi/chi/v5"
	"github.com/hashicorp/golang-lru/v2/expirable"
	"github.com/redis/go-redis/v9"
	"github.com/samber/lo"
	"golang.org/x/sync/semaphore"
	"golang.org/x/sync/singleflight"
	"tangled.org/core/api/tangled"
	"tangled.org/core/gitutil"
	"tangled.org/core/idresolver"
	"tangled.org/core/knotmirror/config"
	"tangled.org/core/knotmirror/knotstream"
	"tangled.org/core/knotmirror/repoindexer"
	"tangled.org/core/log"
	"tangled.org/core/xrpc/serviceauth"
)

type Xrpc struct {
	cfg            *config.Config
	db             *sql.DB
	rdb            *redis.Client
	indexer        *repoindexer.Indexer
	resolver       *idresolver.Resolver
	ks             *knotstream.KnotStream
	logger         *slog.Logger
	httpClient     *http.Client
	internalClient *http.Client
	v2Client       *http.Client
	// write usually takes longer. for example; merge
	v2WriteClient  *http.Client
	committers     *expirable.LRU[string, []string]
	committerGroup singleflight.Group
	// treeGroup coalesces concurrent identical tree walks. Results are shared across goroutines and must be treated as immutable.
	treeGroup     singleflight.Group
	gitSem        *semaphore.Weighted
	inflight      *inflightTracker
	serviceSigner *serviceauth.Signer
}

func New(logger *slog.Logger, cfg *config.Config, db *sql.DB, rdb *redis.Client, indexer *repoindexer.Indexer, resolver *idresolver.Resolver, ks *knotstream.KnotStream) *Xrpc {
	httpClient := &http.Client{
		Timeout: 30 * time.Second,
	}
	if cfg.KnotSSRF {
		httpClient.Transport = ssrf.PublicOnlyTransport()
	}
	return &Xrpc{
		cfg:            cfg,
		db:             db,
		rdb:            rdb,
		indexer:        indexer,
		resolver:       resolver,
		ks:             ks,
		logger:         log.SubLogger(logger, "xrpc"),
		httpClient:     httpClient,
		internalClient: &http.Client{Timeout: time.Second},
		v2Client:       &http.Client{Timeout: 10 * time.Second},
		v2WriteClient:  &http.Client{Timeout: 5 * time.Minute},
		committers:     expirable.NewLRU[string, []string](committerCacheCapacity, nil, committerCacheFreshness),
		gitSem:         semaphore.NewWeighted(64),
		inflight:       newInflightTracker(),
	}
}

func (x *Xrpc) SetServiceSigner(signer *serviceauth.Signer) {
	x.serviceSigner = signer
}

func (x *Xrpc) Router() http.Handler {
	r := chi.NewRouter()
	r.Use(metricsMiddleware)
	r.With(x.inflight.middleware).Get("/"+tangled.GitTemp2GetCommitStatsNSID, x.GetCommitStats)

	r.Group(func(r chi.Router) {
		r.Use(x.inflight.middleware)
		r.Use(x.forwardSuspended)
		r.Use(x.limitGitConcurrency)

		r.Get("/"+tangled.GitTempGetArchiveNSID, x.GetArchive)
		r.Get("/"+tangled.GitTempGetBlobNSID, x.GetBlob)
		r.Get("/"+tangled.GitTempGetBranchNSID, x.GetBranch)
		// r.Get("/"+tangled.GitTempGetCommitNSID, x.GetCommit) // todo
		// r.Get("/"+tangled.GitTempGetDiffNSID, x.GetDiff) // todo
		r.Get("/"+tangled.GitTempGetEntryNSID, x.GetEntry) // todo
		r.Get("/"+tangled.GitTempFormatPatchNSID, x.FormatPatch)
		// r.Get("/"+tangled.GitTempGetHeadNSID, x.GetHead) // todo
		r.Get("/"+tangled.GitTempGetMergeBaseNSID, x.GetMergeBase)
		r.Get("/"+tangled.GitTempGetTagNSID, x.GetTag) // using types.Response
		r.Get("/"+tangled.GitTempGetTreeNSID, x.GetTree)
		r.Get("/"+tangled.GitTempListBranchesNSID, x.ListBranches) // wip, unknown output
		r.Get("/"+tangled.GitTempListCommitsNSID, x.ListCommits)
		r.Get("/"+tangled.GitTempListLanguagesNSID, x.ListLanguages)
		r.Get("/"+tangled.GitTempListTagsNSID, x.ListTags)
	})

	r.Group(func(r chi.Router) {
		r.Use(x.inflight.middleware)
		r.Use(x.forwardSuspended)

		r.Post("/"+tangled.SyncRequestCrawlNSID, x.RequestCrawl)

		// query
		r.Get("/sh.tangled.git.temp2.getBlame", x.proxyV2)
		r.Get("/sh.tangled.git.temp2.getBlob", x.proxyV2)
		r.Get("/sh.tangled.git.temp2.getDiff", x.proxyV2)
		r.Get("/sh.tangled.git.temp2.getInterdiff", x.proxyV2)
		r.Get("/sh.tangled.git.temp2.mergeCheck", x.proxyV2)
		r.Get("/org.tangled.temp.git.getArchive", x.proxyV2)
		r.Get("/org.tangled.temp.git.getBlob", x.proxyV2)
		r.Get("/org.tangled.temp.git.getBranch", x.proxyV2)
		r.Get("/org.tangled.temp.git.getEntry", x.proxyV2)
		r.Get("/org.tangled.temp.git.getMergeBase", x.proxyV2)
		r.Get("/org.tangled.temp.git.getRef", x.proxyV2)
		r.Get("/org.tangled.temp.git.getTag", x.proxyV2)
		r.Get("/org.tangled.temp.git.getTree", x.proxyV2)
		r.Get("/org.tangled.temp.git.listBranches", x.proxyV2)
		r.Get("/org.tangled.temp.git.listCommits", x.proxyV2)
		r.Get("/org.tangled.temp.git.listTags", x.proxyV2)

		// procedure
		r.Post("/sh.tangled.git.mergeCommit", x.proxyV2)
		r.Post("/org.tangled.temp.git.mergeCommit", x.proxyV2)
		r.Post("/org.tangled.temp.git.deleteBranch", x.proxyV2)
	})

	return r
}

func (x *Xrpc) proxyV2(w http.ResponseWriter, r *http.Request) {
	x.logger.Debug("v2", "host", x.cfg.V2Host)
	u, err := url.Parse(x.cfg.V2Host)
	if err != nil {
		writeJson(w, http.StatusInternalServerError, atclient.ErrorBody{Name: "InternalError", Message: "failed to proxy to v2 mirror"})
		return
	}
	x.proxyRequest(w, r, u.Host, u.Scheme)
}

func (x *Xrpc) proxyRequest(w http.ResponseWriter, r *http.Request, hostname, scheme string) {
	req := r
	respWriter := w

	u := req.URL
	u.Scheme = scheme
	u.Host = hostname
	upstreamReq, err := http.NewRequest(req.Method, u.String(), req.Body)
	if err != nil {
		x.logger.Warn("proxy request failed", "err", err)
		writeJson(w, http.StatusBadRequest, atclient.ErrorBody{Name: "BadRequest", Message: "failed to proxy to v2 mirror"})
		return
	}

	// copy subset of request headers
	for _, hdr := range []string{"Accept", "User-Agent", "Authorization", "Via", "Content-Type", "Content-Length"} {
		val := req.Header.Get(hdr)
		if val != "" {
			upstreamReq.Header.Set(hdr, val)
		}
	}

	client := x.v2Client
	if req.Method != http.MethodGet {
		client = x.v2WriteClient
	}
	upstreamResp, err := client.Do(upstreamReq)
	if err != nil {
		x.logger.Warn("proxy request failed", "err", err)
		writeJson(w, http.StatusBadRequest, atclient.ErrorBody{Name: "BadRequest", Message: "failed to proxy to v2 mirror"})
		return
	}
	defer upstreamResp.Body.Close()

	// copy a subset of response headers
	for _, hdr := range []string{"Content-Type", "Content-Length", "Location"} {
		val := upstreamResp.Header.Get(hdr)
		if val != "" {
			respWriter.Header().Set(hdr, val)
		}
	}
	respWriter.WriteHeader(upstreamResp.StatusCode)

	_, err = io.Copy(respWriter, upstreamResp.Body)
	if err != nil {
		x.logger.Error("error copying proxy body", "err", err)
	}
}

func writeJson(w http.ResponseWriter, status int, response any) error {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	if err := json.NewEncoder(w).Encode(response); err != nil {
		return err
	}
	return nil
}

func writeErr(w http.ResponseWriter, err error) error {
	var apiErr *atclient.APIError
	if errors.As(err, &apiErr) {
		return writeJson(w, apiErr.StatusCode, atclient.ErrorBody{Name: apiErr.Name, Message: apiErr.Message})
	}
	return writeJson(w, http.StatusInternalServerError, atclient.ErrorBody{Name: "InternalServerError", Message: "internal server error"})
}
func setCacheControl(w http.ResponseWriter, refs ...string) {
	if len(refs) > 0 && lo.EveryBy(refs, func(ref string) bool { return gitutil.Rev(ref).IsObjectID() }) {
		w.Header().Set("Cache-Control", "public, max-age=31536000, immutable")
	} else {
		// ref names are mutable, no-cache here lets edge caches cache the response
		w.Header().Set("Cache-Control", "private, no-store")
	}
}

func (x *Xrpc) limitGitConcurrency(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		ctx, cancel := context.WithTimeout(r.Context(), 2*time.Second)
		defer cancel()

		if err := x.gitSem.Acquire(ctx, 1); err != nil {
			x.logger.Warn("git concurrency limit reached, shedding request", "path", r.URL.Path, "err", err)
			w.Header().Set("Retry-After", "1")
			writeJson(w, http.StatusTooManyRequests, atclient.ErrorBody{
				Name:    "RateLimitExceeded",
				Message: "server busy, please retry shortly",
			})
			return
		}
		defer x.gitSem.Release(1)

		next.ServeHTTP(w, r)
	})
}
