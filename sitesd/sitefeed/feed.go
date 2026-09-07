package sitefeed

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"sync"
	"time"

	"tangled.org/core/appview/cache"
	"tangled.org/core/appview/models"
	"tangled.org/core/hostutil"
	"tangled.org/core/knotfeed"
	"tangled.org/core/log"
	"tangled.org/core/sitesd/cloudflare"
	"tangled.org/core/sitesd/config"
	"tangled.org/core/sitesd/reposync"
	"tangled.org/core/sitesd/sites"
	"tangled.org/core/sitesd/worker"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/go-git/go-git/v5/plumbing"
	"github.com/redis/go-redis/v9"
)

const (
	registrationRetry    = 30 * time.Second
	maxConcurrentDeploys = 4
	deployTimeout        = 10 * time.Minute
)

type feedSource struct {
	cancel context.CancelFunc
}

type Feed struct {
	rdb    *cache.Cache
	cfg    *config.Config
	cf     *cloudflare.Client
	wrk    *worker.Client
	locks  *reposync.Registry
	logger *slog.Logger

	fetchCtx func(context.Context, string) (*worker.DeployContext, error)
	deploy   func(context.Context, *cloudflare.Client, *config.Config, *models.Repo, string, string) error
	record   func(context.Context, *worker.Client, *models.SiteDeploy) error

	deploySlots chan struct{}

	pendingSha   sync.Map
	lastDeployed sync.Map

	mu      sync.Mutex
	sources map[string]*feedSource
}

func New(rdb *cache.Cache, cfg *config.Config, cf *cloudflare.Client, wrk *worker.Client, locks *reposync.Registry, logger *slog.Logger) *Feed {
	return &Feed{
		rdb:         rdb,
		cfg:         cfg,
		cf:          cf,
		wrk:         wrk,
		locks:       locks,
		logger:      log.SubLogger(logger, "sitefeed"),
		fetchCtx:    wrk.GetDeployContext,
		deploy:      sites.Deploy,
		record:      recordDeploy,
		deploySlots: make(chan struct{}, maxConcurrentDeploys),
		sources:     make(map[string]*feedSource),
	}
}

func recordDeploy(ctx context.Context, wrk *worker.Client, deploy *models.SiteDeploy) error {
	if wrk == nil {
		return nil
	}
	dc := &worker.DeployContext{
		RepoDid: deploy.RepoDid.String(),
		Branch:  deploy.Branch,
		Dir:     deploy.Dir,
	}
	return wrk.RecordDeploy(ctx, dc, deploy.CommitSHA, string(deploy.Status), string(deploy.Trigger), deploy.Error)
}

func (f *Feed) Subscribe(ctx context.Context, domain string) {
	host, noTLS, err := hostutil.ParseHostname(domain)
	if err != nil {
		f.logger.Warn("unparseable knot domain, not subscribing", "domain", domain, "err", err)
		return
	}

	f.mu.Lock()
	if _, ok := f.sources[host]; ok {
		f.mu.Unlock()
		return
	}
	srcCtx, cancel := context.WithCancel(ctx)
	src := &feedSource{cancel: cancel}
	f.sources[host] = src
	f.mu.Unlock()

	go func() {
		defer f.forget(host, src)
		f.consumer(host, noTLS).Run(srcCtx)
	}()
}

func (f *Feed) Unsubscribe(domain string) {
	host, _, err := hostutil.ParseHostname(domain)
	if err != nil {
		f.logger.Warn("unparseable knot domain, not unsubscribing", "domain", domain, "err", err)
		return
	}

	f.mu.Lock()
	src, ok := f.sources[host]
	delete(f.sources, host)
	f.mu.Unlock()
	if ok {
		f.logger.Info("unsubscribed from knot firehose", "host", host)
		src.cancel()
	}
}

func (f *Feed) forget(host string, src *feedSource) {
	f.mu.Lock()
	defer f.mu.Unlock()
	if f.sources[host] == src {
		delete(f.sources, host)
	}
}

func (f *Feed) consumer(host string, noTLS bool) *knotfeed.Consumer {
	return &knotfeed.Consumer{
		Host:   host,
		NoTLS:  noTLS,
		Logger: f.logger,

		LoadCursor:  f.loadCursor(host),
		StoreCursor: f.storeCursor(host),
		Handle:      f.handle(host),
		OutdatedReplay: func(_ context.Context, feed knotfeed.Feed) knotfeed.Cursor {
			f.logger.Warn("site feed cursor is behind the knot, resuming live", "host", host, "feed", feed)
			return feed.Live(time.Now())
		},
	}
}

func (f *Feed) loadCursor(host string) func(context.Context) (knotfeed.Cursor, error) {
	return func(ctx context.Context) (knotfeed.Cursor, error) {
		if f.rdb == nil {
			return knotfeed.Cursor{}, nil
		}
		raw, err := f.rdb.Get(ctx, f.cursorKey(host)).Result()
		if errors.Is(err, redis.Nil) {
			return knotfeed.Cursor{}, nil
		}
		if err != nil {
			return knotfeed.Cursor{}, fmt.Errorf("loading site feed cursor: %w", err)
		}
		cursor, err := knotfeed.ParseCursor(raw)
		if err != nil {
			f.logger.Warn("unreadable site feed cursor, resuming live", "host", host, "err", err)
			if err := f.rdb.Del(ctx, f.cursorKey(host)).Err(); err != nil {
				return knotfeed.Cursor{}, fmt.Errorf("clearing unreadable site feed cursor: %w", err)
			}
			return knotfeed.Cursor{}, nil
		}
		return cursor, nil
	}
}

func (f *Feed) storeCursor(host string) func(context.Context, knotfeed.Cursor) error {
	return func(ctx context.Context, cursor knotfeed.Cursor) error {
		if f.rdb == nil {
			return nil
		}
		return f.rdb.Set(ctx, f.cursorKey(host), cursor.Encode(), 0).Err()
	}
}

func (f *Feed) cursorKey(host string) string {
	return "sitefeed:cursor:" + host
}

func (f *Feed) handle(host string) func(context.Context, knotfeed.Message) error {
	return func(ctx context.Context, msg knotfeed.Message) error {
		if msg.Type != knotfeed.TypeCommit || msg.Commit == nil {
			return nil
		}
		var errs []error
		for _, op := range msg.Commit.Records {
			if op.Collection != knotfeed.GitRefCollection {
				continue
			}
			errs = append(errs, f.refOp(ctx, host, msg.Commit.Repo, op))
		}
		return errors.Join(errs...)
	}
}

func (f *Feed) refOp(ctx context.Context, host string, repoDid syntax.DID, op knotfeed.RecordOp) error {
	logger := f.logger.With("knot", host, "repo_did", repoDid)

	refname, ok := knotfeed.UnescapeRkey(op.Rkey)
	if !ok {
		logger.Warn("undecodable git ref rkey", "rkey", op.Rkey)
		return nil
	}

	if op.Deleted() {
		return nil
	}

	record, err := knotfeed.DecodeRefRecord(op.Bytes)
	if err != nil {
		logger.Warn("undecodable git ref record", "ref", refname, "err", err)
		return nil
	}

	ctxInfo, err := f.fetchCtx(ctx, repoDid.String())
	if err != nil {
		return fmt.Errorf("fetching deploy context for %s: %w", repoDid, err)
	}
	if ctxInfo == nil {
		return nil
	}

	repoKnot, _, err := hostutil.ParseHostname(ctxInfo.Knot)
	if err != nil {
		logger.Warn("repo names an unparseable knot, dropping the record", "repo_knot", ctxInfo.Knot)
		return nil
	}
	if repoKnot != host {
		logger.Info("dropping a ref record from a knot that doesn't host the repo", "repo_knot", ctxInfo.Knot)
		return nil
	}

	ref := plumbing.ReferenceName(refname)
	if ref.IsBranch() {
		return f.maybeDeploy(ctx, ctxInfo, ref.Short(), record.Sha)
	}
	return nil
}

func (f *Feed) maybeDeploy(ctx context.Context, ctxInfo *worker.DeployContext, branch string, sha knotfeed.ObjectID) error {
	if f.cf == nil || !f.cf.Enabled() {
		return nil
	}
	if ctxInfo.Branch != branch {
		return nil
	}
	select {
	case f.deploySlots <- struct{}{}:
	default:
		f.logger.Warn("deploy queue saturated, dropping the deploy", "repo", ctxInfo.RepoDid, "branch", branch)
		f.recordDroppedDeploy(ctxInfo, sha.String(), "deploy queue saturated")
		return nil
	}
	f.pendingSha.Store(ctxInfo.RepoDid, sha)
	go func() {
		defer func() { <-f.deploySlots }()
		unlock := f.locks.Lock(ctxInfo.RepoDid)
		defer unlock()
		if latest, ok := f.pendingSha.Load(ctxInfo.RepoDid); !ok || latest.(knotfeed.ObjectID) != sha {
			f.logger.Info("superseded push deploy skipped", "repo", ctxInfo.RepoDid, "branch", branch, "sha", sha)
			return
		}
		if done, ok := f.lastDeployed.Load(ctxInfo.RepoDid); ok && done.(knotfeed.ObjectID) == sha {
			f.logger.Info("duplicate push deploy skipped", "repo", ctxInfo.RepoDid, "sha", sha)
			return
		}
		deployCtx, cancel := context.WithTimeout(context.Background(), deployTimeout)
		defer cancel()
		f.triggerDeploy(deployCtx, ctxInfo, sha.String())
		f.lastDeployed.Store(ctxInfo.RepoDid, sha)
	}()
	return nil
}

func (f *Feed) recordDroppedDeploy(ctxInfo *worker.DeployContext, sha, reason string) {
	deploy := &models.SiteDeploy{
		RepoDid:   syntax.DID(ctxInfo.RepoDid),
		Branch:    ctxInfo.Branch,
		Dir:       ctxInfo.Dir,
		CommitSHA: sha,
		Trigger:   models.SiteDeployTriggerPush,
		Status:    models.SiteDeployStatusFailure,
		Error:     reason,
	}
	if err := f.record(context.Background(), f.wrk, deploy); err != nil {
		f.logger.Error("failed to record the dropped deploy", "repo", ctxInfo.RepoDid, "err", err)
	}
}

func (f *Feed) triggerDeploy(ctx context.Context, ctxInfo *worker.DeployContext, sha string) {
	logger := f.logger.With("repo", ctxInfo.RepoDid)

	repo := &models.Repo{
		Did:     ctxInfo.OwnerDid,
		Name:    ctxInfo.Name,
		Rkey:    ctxInfo.Rkey,
		Knot:    ctxInfo.Knot,
		RepoDid: ctxInfo.RepoDid,
	}

	deploy := &models.SiteDeploy{
		RepoDid:   syntax.DID(ctxInfo.RepoDid),
		Branch:    ctxInfo.Branch,
		Dir:       ctxInfo.Dir,
		CommitSHA: sha,
		Trigger:   models.SiteDeployTriggerPush,
	}

	deployErr := f.deploy(ctx, f.cf, f.cfg, repo, ctxInfo.Branch, ctxInfo.Dir)
	if deployErr != nil {
		logger.Error("sites: R2 sync failed on push", "err", deployErr)
		deploy.Status = models.SiteDeployStatusFailure
		deploy.Error = deployErr.Error()
	} else {
		deploy.Status = models.SiteDeployStatusSuccess
	}

	recordCtx, recordCancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer recordCancel()
	if err := f.record(recordCtx, f.wrk, deploy); err != nil {
		logger.Error("sites: failed to record deploy", "err", err)
	}

	if deployErr == nil {
		logger.Info("site deployed to r2")
	}
}
