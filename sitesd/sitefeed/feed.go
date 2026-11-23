package sitefeed

import (
	"context"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"strconv"
	"strings"
	"sync"
	"time"

	"tangled.org/core/api/org_tangled"
	"tangled.org/core/hostutil"
	"tangled.org/core/jetstream"
	"tangled.org/core/log"
	"tangled.org/core/sitesd/cache"
	"tangled.org/core/sitesd/cloudflare"
	"tangled.org/core/sitesd/config"
	"tangled.org/core/sitesd/models"
	"tangled.org/core/sitesd/reposync"
	"tangled.org/core/sitesd/sites"
	"tangled.org/core/sitesd/worker"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/redis/go-redis/v9"
)

const (
	deployTimeout = 10 * time.Minute
	// the worker being down stalls the stream rather than skipping pushes, since jetstream moves its cursor past a failed event
	workerRetry = 5 * time.Second

	refsCollection = org_tangled.GitRefsNSID
	refsRkey       = "self"
	cursorKey      = "sitefeed:jetstream:cursor"
)

type Feed struct {
	rdb       *cache.Cache
	cfg       *config.Config
	cf        *cloudflare.Client
	wrk       *worker.Client
	locks     *reposync.Registry
	deployCtx context.Context
	logger    *slog.Logger
	// only repos on these knots deploy. an empty list lets every knot deploy
	knots map[string]bool
	retry time.Duration

	fetchCtx func(context.Context, string) (*worker.DeployContext, error)
	cleanup  func(context.Context, string) error
	deploy   func(context.Context, *cloudflare.Client, *config.Config, *models.Repo, string, string) error
	record   func(context.Context, *worker.Client, *models.SiteDeploy) error

	pendingSha   sync.Map
	lastDeployed sync.Map
}

func New(rdb *cache.Cache, cfg *config.Config, cf *cloudflare.Client, wrk *worker.Client, locks *reposync.Registry, deployCtx context.Context, knots []string, logger *slog.Logger) *Feed {
	allowed := make(map[string]bool, len(knots))
	for _, knot := range knots {
		if host, _, err := hostutil.ParseHostname(knot); err == nil {
			allowed[host] = true
		}
	}
	return &Feed{
		rdb:       rdb,
		cfg:       cfg,
		cf:        cf,
		wrk:       wrk,
		locks:     locks,
		deployCtx: deployCtx,
		logger:    log.SubLogger(logger, "sitefeed"),
		knots:     allowed,
		retry:     workerRetry,
		fetchCtx:  wrk.GetDeployContext,
		cleanup:   wrk.CleanupRepoSite,
		deploy:    sites.Deploy,
		record:    recordDeploy,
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

// Run follows every repo's refs snapshot on the jetstream at endpoint until ctx ends
func (f *Feed) Run(ctx context.Context, endpoint string) error {
	jc, err := jetstream.NewJetstreamClient(endpoint, []string{refsCollection}, nil, f.logger, cursorDB{f.rdb}, false, false)
	if err != nil {
		return fmt.Errorf("setting up the jetstream client: %w", err)
	}
	return jc.StartJetstream(ctx, f.handle)
}

// without redis every restart starts from now, so pushes made while sitesd was down never deploy
type cursorDB struct{ rdb *cache.Cache }

func (c cursorDB) GetLastTimeUs() (int64, error) {
	if c.rdb == nil {
		return 0, errors.New("no redis to keep the cursor in")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	raw, err := c.rdb.Get(ctx, cursorKey).Result()
	if errors.Is(err, redis.Nil) {
		return 0, errors.New("no cursor saved yet")
	}
	if err != nil {
		return 0, err
	}
	return strconv.ParseInt(raw, 10, 64)
}

// the run ctx is already gone by the last save, so this takes its own
func (c cursorDB) SaveLastTimeUs(us int64) error {
	if c.rdb == nil {
		return nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	return c.rdb.Set(ctx, cursorKey, strconv.FormatInt(us, 10), 0).Err()
}

func (f *Feed) handle(ctx context.Context, evt *jetstream.Event) error {
	if evt.Kind == jetstream.EventKindAccount {
		a := evt.Account
		if a == nil || a.Active || a.Status == nil || *a.Status != "deleted" || (a.Did != "" && a.Did != evt.Did) {
			return nil
		}
		if did, err := syntax.ParseDID(evt.Did); err == nil && (did.Method() == "plc" || did.Method() == "web") {
			return f.cleanup(ctx, evt.Did)
		}
		return nil
	}
	c := evt.Commit
	if evt.Kind != jetstream.EventKindCommit || c == nil || c.Collection != refsCollection || c.RKey != refsRkey {
		return nil
	}
	if c.Operation != jetstream.CommitOperationCreate && c.Operation != jetstream.CommitOperationUpdate {
		return nil
	}
	logger := f.logger.With("repo_did", evt.Did)
	heads, err := branchHeads(c.Record)
	if err != nil {
		logger.Warn("undecodable refs record", "err", err)
		return nil
	}
	if len(heads) == 0 {
		return nil
	}

	ctxInfo, err := f.deployContext(ctx, evt.Did)
	if err != nil || ctxInfo == nil {
		return err
	}
	repoKnot, _, err := hostutil.ParseHostname(ctxInfo.Knot)
	if err != nil || (len(f.knots) > 0 && !f.knots[repoKnot]) {
		logger.Info("repo is on a knot sitesd doesn't deploy from, skipping it", "repo_knot", ctxInfo.Knot)
		return nil
	}
	sha, ok := heads[ctxInfo.Branch]
	if !ok {
		return nil
	}
	return f.maybeDeploy(ctx, ctxInfo, ctxInfo.Branch, sha)
}

// deployContext keeps asking the worker until it answers, a repo it refuses for good just gets no deploy
func (f *Feed) deployContext(ctx context.Context, repoDid string) (*worker.DeployContext, error) {
	for {
		ctxInfo, err := f.fetchCtx(ctx, repoDid)
		if err == nil {
			return ctxInfo, nil
		}
		if perRepoRefusal(err) {
			f.logger.Warn("repo is not authorized for site deploys, skipping its push", "repo_did", repoDid, "err", err)
			return nil, nil
		}
		f.logger.Error("couldn't fetch the deploy context, retrying", "repo_did", repoDid, "err", err)
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-time.After(f.retry):
		}
	}
}

// branchHeads reads the "<sha> <refname>" lines the knot packs into the snapshot, keyed by branch name
func branchHeads(raw json.RawMessage) (map[string]string, error) {
	var record struct {
		Refs struct {
			Bytes string `json:"$bytes"`
		} `json:"refs"`
	}
	if err := json.Unmarshal(raw, &record); err != nil {
		return nil, err
	}
	refs, err := base64.RawStdEncoding.DecodeString(strings.TrimRight(record.Refs.Bytes, "="))
	if err != nil {
		return nil, fmt.Errorf("parsing $bytes base64: %w", err)
	}
	heads := make(map[string]string)
	for _, line := range strings.Split(string(refs), "\n") {
		sha, name, ok := strings.Cut(line, " ")
		branch, isHead := strings.CutPrefix(name, "refs/heads/")
		if !ok || !isHead || branch == "" || !objectID(sha) {
			continue
		}
		heads[branch] = sha
	}
	return heads, nil
}

// sha1 or sha256, the knot serves both object formats
func objectID(sha string) bool {
	if len(sha) != 40 && len(sha) != 64 {
		return false
	}
	_, err := hex.DecodeString(sha)
	return err == nil && strings.ToLower(sha) == sha
}

func perRepoRefusal(err error) bool {
	var denied *worker.Error
	if !errors.As(err, &denied) || denied.NSID != "org.tangled.temp.repo.getDeployContext" {
		return false
	}
	switch denied.Name {
	case "NotOwner", "RepoNotFound", "HandleNotOwned", "HandleUnknown", "SiteConfigDisputed":
		return true
	default:
		return false
	}
}

func (f *Feed) maybeDeploy(ctx context.Context, ctxInfo *worker.DeployContext, branch, sha string) error {
	if f.cf == nil || !f.cf.Enabled() {
		return nil
	}
	if ctxInfo.Branch != branch {
		return nil
	}
	done, ok := f.locks.Begin()
	if !ok {
		return context.Canceled
	}
	release, ok := f.locks.TryAcquire()
	if !ok {
		defer done()
		f.logger.Warn("deploy ceiling reached, dropping the deploy", "repo", ctxInfo.RepoDid, "branch", branch)
		f.recordDroppedDeploy(ctxInfo, sha, "deploy ceiling reached")
		return nil
	}
	f.pendingSha.Store(ctxInfo.RepoDid, sha)
	go func() {
		defer done()
		defer release()
		deployCtx, cancel := context.WithTimeout(f.deployCtx, deployTimeout)
		defer cancel()
		unlock, err := f.locks.Lock(deployCtx, ctxInfo.RepoDid)
		if err != nil {
			f.logger.Info("repo lock abandoned", "repo", ctxInfo.RepoDid, "branch", branch, "sha", sha, "err", err)
			f.recordDroppedDeploy(ctxInfo, sha, "repo lock abandoned: "+err.Error())
			return
		}
		defer unlock()
		if latest, ok := f.pendingSha.Load(ctxInfo.RepoDid); !ok || latest.(string) != sha {
			f.logger.Info("superseded push deploy skipped", "repo", ctxInfo.RepoDid, "branch", branch, "sha", sha)
			return
		}
		if done, ok := f.lastDeployed.Load(ctxInfo.RepoDid); ok && done.(string) == sha {
			f.logger.Info("duplicate push deploy skipped", "repo", ctxInfo.RepoDid, "sha", sha)
			return
		}
		if f.triggerDeploy(deployCtx, ctxInfo, sha) {
			f.lastDeployed.Store(ctxInfo.RepoDid, sha)
		}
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
	recordCtx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	if err := f.record(recordCtx, f.wrk, deploy); err != nil {
		f.logger.Error("failed to record the dropped deploy", "repo", ctxInfo.RepoDid, "err", err)
	}
}

func (f *Feed) triggerDeploy(ctx context.Context, ctxInfo *worker.DeployContext, sha string) bool {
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
	recordErr := f.record(recordCtx, f.wrk, deploy)
	if recordErr != nil {
		logger.Error("sites: failed to record deploy", "err", recordErr)
	}
	if deployErr == nil && recordErr == nil {
		logger.Info("site deployed to r2")
		return true
	}
	return false
}
