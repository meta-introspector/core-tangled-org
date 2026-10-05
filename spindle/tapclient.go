package spindle

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"net"
	"net/http"
	"net/url"
	"slices"
	"sync"
	"time"

	comatproto "github.com/bluesky-social/indigo/api/atproto"
	"github.com/bluesky-social/indigo/atproto/syntax"
	indigoxrpc "github.com/bluesky-social/indigo/xrpc"
	"tangled.org/core/api/tangled"
	avmodels "tangled.org/core/appview/models"
	"tangled.org/core/gitutil"
	"tangled.org/core/log"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
	"tangled.org/core/spindle/netguard"
	"tangled.org/core/tapc"
	"tangled.org/core/tid"
	"tangled.org/core/workflow"
)

const (
	maxPendingPerRepo = 64
	pendingCollabTTL  = 10 * time.Minute
)

// blobs are fetched from user controlled PDSes so protect our transport
// from dialing internal addresses
var guardedBlobClient = &http.Client{
	Transport: &http.Transport{
		DialContext: (&net.Dialer{
			Timeout:   30 * time.Second,
			KeepAlive: 30 * time.Second,
			Control:   netguard.RefuseSpecialPurposeAddrs,
		}).DialContext,
		ForceAttemptHTTP2:     true,
		MaxIdleConns:          100,
		IdleConnTimeout:       90 * time.Second,
		TLSHandshakeTimeout:   10 * time.Second,
		ExpectContinueTimeout: 1 * time.Second,
	},
}

type pendingCollabEvent struct {
	evt *tapc.RecordEventData
	at  time.Time
}

type Tap struct {
	logger         *slog.Logger
	spindle        *Spindle
	pendingMu      sync.Mutex
	pendingCollabs map[syntax.DID][]pendingCollabEvent

	// the backfill and jetstream race on the same rev row, this keeps them ordered
	recordMu sync.Mutex
}

func NewTapClient(s *Spindle) *Tap {
	return &Tap{
		logger:         log.SubLogger(s.l, "tapclient"),
		spindle:        s,
		pendingCollabs: make(map[syntax.DID][]pendingCollabEvent),
	}
}

func (t *Tap) Start(ctx context.Context) {
	go t.purgePendingCollabsLoop(ctx)
}

func (t *Tap) processEvent(ctx context.Context, evt tapc.Event) error {
	if evt.Type != tapc.EvtRecord || evt.Record == nil {
		return nil
	}
	var process func(context.Context, *tapc.RecordEventData) error
	switch evt.Record.Collection.String() {
	case tangled.RepoNSID:
		process = t.processRepo
	case tangled.RepoCollaboratorNSID:
		process = t.processCollaborator
	default:
		return nil
	}
	t.recordMu.Lock()
	defer t.recordMu.Unlock()
	return t.processNewer(ctx, evt.Record, process)
}

// callers hold recordMu, this doesn't take it
func (t *Tap) processNewer(ctx context.Context, evt *tapc.RecordEventData, process func(context.Context, *tapc.RecordEventData) error) error {
	source := "backfill"
	if evt.Live {
		source = "live"
	}
	uri := evt.AtUri().String()
	if evt.Rev != "" {
		handled, err := t.spindle.db.RecordRev(uri)
		if err != nil {
			return fmt.Errorf("reading rev of %s: %w", uri, err)
		}
		if evt.Rev < handled {
			t.logger.Info("skipping a record older than the version spindle has", "uri", uri, "rev", evt.Rev, "handled_rev", handled, "live", evt.Live)
			t.spindle.metrics.RecordRepoRecord(source, "stale")
			return nil
		}
	}
	if err := process(ctx, evt); err != nil {
		t.spindle.metrics.RecordRepoRecord(source, "failed")
		return err
	}
	t.spindle.metrics.RecordRepoRecord(source, "applied")
	if evt.Rev == "" {
		return nil
	}
	if err := t.spindle.db.SetRecordRev(uri, evt.Rev); err != nil {
		return fmt.Errorf("saving rev of %s: %w", uri, err)
	}
	return nil
}

func (t *Tap) processRepo(ctx context.Context, evt *tapc.RecordEventData) error {
	l := t.logger.With("collection", tangled.RepoNSID, "did", evt.Did, "rkey", evt.Rkey)

	ownerDid := evt.Did
	rkey := evt.Rkey

	switch evt.Action {
	case tapc.RecordCreateAction, tapc.RecordUpdateAction:
		record := tangled.Repo{}
		if err := json.Unmarshal(evt.Record, &record); err != nil {
			l.Warn("skipping invalid repo record", "err", err)
			return nil
		}

		hostname := t.spindle.cfg.Server.Hostname
		prior, priorErr := t.spindle.db.GetRepoByOwnerRkey(ownerDid, rkey)
		knownRepo := priorErr == nil

		if record.Spindle == nil || *record.Spindle != hostname {
			if knownRepo {
				l.Info("tearing down repo reassigned from this spindle", "newSpindle", record.Spindle)
				return t.teardownRepo(ctx, l, prior, ownerDid, rkey)
			}
			return nil
		}

		if record.RepoDid == nil || *record.RepoDid == "" {
			l.Warn("skipping repo record without repoDid")
			return nil
		}
		repoDid, err := syntax.ParseDID(*record.RepoDid)
		if err != nil {
			l.Warn("skipping repo record with malformed repoDid", "value", *record.RepoDid, "err", err)
			return nil
		}

		if ban, err := t.spindle.db.IsBanned(repoDid, ownerDid); err != nil {
			return fmt.Errorf("checking bans: %w", err)
		} else if ban != nil {
			l.Warn("refusing banned repo")
			// wiping is best-effort and retried by the next record or
			// resumeWipes; nacking would poison redelivery on any
			// persistent cleanup failure
			if err := t.spindle.WipeRepo(ctx, repoDid, "banned"); err != nil {
				l.Error("wipe of banned repo failed", "err", err)
			}
			return nil
		}

		enrolled, err := db.Enrolls(t.spindle.db, ownerDid)
		if err != nil {
			return fmt.Errorf("checking enrollment: %w", err)
		}
		if !enrolled {
			l.Warn("Rejecting this repo record: owner isn't on allow-list.", "owner", ownerDid)
			return nil
		}

		// a repo did already owned by someone else is a hijack attempt
		existingRepo, err := t.spindle.db.GetRepoByDid(repoDid)
		if err == nil {
			if existingRepo.Owner != ownerDid {
				l.Warn("rejecting repo record: repoDid already registered by another owner", "repoDid", repoDid, "existingOwner", existingRepo.Owner, "newOwner", ownerDid)
				return nil
			}
		} else if !errors.Is(err, sql.ErrNoRows) {
			return fmt.Errorf("lookup existing repo by DID: %w", err)
		}

		// recheck at the commit point: a ban landing during the checks above
		// would otherwise register the repo after its wipe already ran
		if ban, err := t.spindle.db.IsBanned(repoDid, ownerDid); err != nil {
			return fmt.Errorf("rechecking bans: %w", err)
		} else if ban != nil {
			l.Warn("repo banned mid-registration")
			return nil
		}

		// the appview keeps the old record as an alias when it renames a repo,
		// so a repo did under another rkey is either a rename or one of those
		// aliases. live events come in write order so the latest one is the
		// rename, but a backfill hands every record over at once in rkey order
		// and has to guess from the records themselves
		siblings, err := t.spindle.db.ReposByDid(repoDid)
		if err != nil {
			return fmt.Errorf("lookup repo siblings: %w", err)
		}
		siblings = slices.DeleteFunc(siblings, func(r db.Repo) bool { return r.Owner != ownerDid || r.Rkey == rkey })
		if len(siblings) > 0 && !evt.Live && !supersedes(record.CreatedAt, rkey, siblings) {
			if !knownRepo {
				l.Info("ignoring backfilled alias of a registered repo", "repoDid", repoDid, "registered", siblings[0].Rkey)
				return nil
			}
			siblings = nil
		}

		repoName := rkey.String()
		if record.Name != nil && *record.Name != "" {
			repoName = *record.Name
		}
		renamed := false
		oldName := ""
		if !knownRepo && len(siblings) > 0 {
			renamed = true
			oldName = existingRepo.Name
			if oldName == "" {
				oldName = existingRepo.Rkey.String()
			}
		}

		if err := t.spindle.e.AddRepo(ownerDid.String(), rbac.ThisServer, repoDid.String()); err != nil {
			l.Error("failed to add repo policy", "err", err)
			return fmt.Errorf("add repo policy: %w", err)
		}

		repo := db.Repo{
			Knot:      record.Knot,
			Owner:     ownerDid,
			Rkey:      rkey,
			RepoDid:   repoDid,
			Name:      repoName,
			CreatedAt: record.CreatedAt,
		}

		if err := t.spindle.db.AddRepo(repo); err != nil {
			l.Error("failed to add repo row", "err", err)
			return fmt.Errorf("add repo: %w", err)
		}
		if t.spindle.feed != nil {
			t.spindle.feed.Subscribe(t.spindle.rootCtx, record.Knot)
		}

		repoCloneUri := t.spindle.newRepoCloneUrl(repo.Knot, repo.RepoDid)
		repoPath := t.spindle.newRepoPath(repo.RepoDid)
		if err := gitutil.SparseSync(ctx, repoCloneUri, repoPath, "", sparseWorkflowDir); err != nil {
			// don't fail here. the repo might just genuinely be empty (in which case
			// SparseSync would error out!)
			l.Debug("failed to sparse-clone git repo, will retry on push", "err", err)
		}

		legacyName := ""
		if record.Name != nil {
			legacyName = *record.Name
		}
		migrateLegacyRepoSecrets(ctx, t.spindle.db, t.spindle.vault, l, ownerDid, legacyName, rkey, repoDid)
		migrateLegacyRepoCasbin(ctx, t.spindle.db, t.spindle.e, l, ownerDid, legacyName, rkey, repoDid)

		for _, sib := range siblings {
			if err := t.spindle.db.DeleteRepoByOwnerRkey(ownerDid, sib.Rkey); err != nil {
				l.Warn("dropping renamed repo row failed", "rkey", sib.Rkey, "err", err)
			}
		}

		if renamed {
			l.Info("repo renamed, firing webhook", "old", oldName, "new", repoName)
			t.spindle.wh.FireRename(ctx, ownerDid, &repo, oldName, repoName)
		}

		t.spindle.jc.AddDid(ownerDid.String())

		t.drainPendingCollabs(ctx, repoDid)
		if t.spindle.scheduler != nil {
			if err := t.spindle.scheduler.RefreshRepo(ctx, repo); err != nil {
				l.Warn("failed to refresh repository schedules", "err", err)
			}
		}

	case tapc.RecordDeleteAction:
		repo, err := t.spindle.db.GetRepoByOwnerRkey(ownerDid, rkey)
		if err != nil {
			l.Info("skipping delete for unknown repo")
			return nil
		}
		return t.teardownRepo(ctx, l, repo, ownerDid, rkey)
	}
	return nil
}

// supersedes guesses whether a backfilled repo record is newer than the rows
// already registered for its repo did. createdAt is only a hint because the
// appview rewrites it to the repo's original creation time on every edit
func supersedes(createdAt string, rkey syntax.RecordKey, registered []db.Repo) bool {
	for _, r := range registered {
		if !newerRepoRecord(createdAt, rkey, r.CreatedAt, r.Rkey) {
			return false
		}
	}
	return true
}

func newerRepoRecord(aAt string, aKey syntax.RecordKey, bAt string, bKey syntax.RecordKey) bool {
	a, aErr := time.Parse(time.RFC3339, aAt)
	b, bErr := time.Parse(time.RFC3339, bAt)
	switch {
	case aErr == nil && bErr == nil && !a.Equal(b):
		return a.After(b)
	case (aErr == nil) != (bErr == nil):
		return aErr == nil
	}
	// tid rkeys predate repo dids, so on a tie the record the did migration
	// rewrote under the repo's name is the live one
	_, aTid := syntax.ParseTID(aKey.String())
	_, bTid := syntax.ParseTID(bKey.String())
	return aTid != nil && bTid == nil
}

func (t *Tap) teardownRepo(ctx context.Context, l *slog.Logger, repo *db.Repo, ownerDid syntax.DID, rkey syntax.RecordKey) error {
	if repo.RepoDid != "" {
		if err := t.spindle.WipeRepo(context.Background(), repo.RepoDid, "repo record removed"); err != nil {
			return err
		}
	} else {
		// rows without a repo did never got past registration
		if err := t.spindle.db.DeleteRepoByOwnerRkey(ownerDid, rkey); err != nil {
			return err
		}
	}
	if t.spindle.feed != nil {
		if left, err := t.spindle.db.CountReposByKnot(repo.Knot); err != nil {
			l.Warn("counting repos left on knot", "knot", repo.Knot, "err", err)
		} else if left == 0 {
			t.spindle.feed.Unsubscribe(repo.Knot)
		}
	}
	// TODO: clear sparse-synced git repo
	return nil
}

func (t *Tap) processCollaborator(ctx context.Context, evt *tapc.RecordEventData) error {
	l := t.logger.With("collection", tangled.RepoCollaboratorNSID, "did", evt.Did, "rkey", evt.Rkey)

	switch evt.Action {
	case tapc.RecordCreateAction, tapc.RecordUpdateAction:
		record := tangled.RepoCollaborator{}
		if err := json.Unmarshal(evt.Record, &record); err != nil {
			l.Warn("skipping invalid collaborator record", "err", err)
			return nil
		}

		actor := evt.Did
		rkey := evt.Rkey

		subjectDid, err := syntax.ParseDID(record.Subject)
		if err != nil {
			l.Info("skipping collaborator with malformed subject DID", "subject", record.Subject, "err", err)
			return nil
		}
		if _, err := t.spindle.res.ResolveIdent(ctx, subjectDid.String()); err != nil {
			l.Info("skipping unresolvable collaborator subject", "subject", subjectDid, "err", err)
			return nil
		}

		repoRefDid, err := syntax.ParseDID(record.Repo)
		if err != nil {
			l.Info("skipping collaborator with non-DID repo ref", "repo", record.Repo, "err", err)
			return nil
		}
		repo, lookupErr := t.spindle.db.GetRepoByDid(repoRefDid)
		if errors.Is(lookupErr, sql.ErrNoRows) {
			t.bufferCollab(repoRefDid, evt)
			l.Info("buffering collaborator until repo arrives", "repo", repoRefDid)
			return nil
		}
		if lookupErr != nil {
			return fmt.Errorf("lookup repo %s: %w", repoRefDid, lookupErr)
		}
		repoDid := repo.RepoDid
		ownerDid := repo.Owner

		if actor != ownerDid {
			l.Info("rejecting collaborator with non-owner actor", "actor", actor, "owner", ownerDid)
			return nil
		}

		ok, err := t.spindle.e.IsCollaboratorInviteAllowed(ownerDid.String(), rbac.ThisServer, repoDid.String())
		if err != nil {
			l.Error("invite permission check failed", "err", err)
			return fmt.Errorf("invite check: %w", err)
		}
		if !ok {
			l.Info("rejecting collaborator invite", "owner", ownerDid, "repo", repoDid)
			return nil
		}

		prior, priorErr := t.spindle.db.GetRepoCollaborator(actor, rkey)
		staleSubject := priorErr == nil && (prior.Subject != subjectDid || prior.RepoDid != repoDid)

		if err := t.spindle.e.AddCollaborator(subjectDid.String(), rbac.ThisServer, repoDid.String()); err != nil {
			l.Error("failed to add collaborator policy", "err", err)
			return fmt.Errorf("add collaborator policy: %w", err)
		}
		if staleSubject {
			if err := t.spindle.e.RemoveCollaborator(prior.Subject.String(), rbac.ThisServer, prior.RepoDid.String()); err != nil {
				l.Error("failed to remove stale collaborator policy", "err", err)
				return fmt.Errorf("remove stale collaborator: %w", err)
			}
		}
		if err := t.spindle.db.AddRepoCollaborator(db.RepoCollaborator{
			OwnerDid: actor,
			Rkey:     rkey,
			Subject:  subjectDid,
			RepoDid:  repoDid,
		}); err != nil {
			l.Error("failed to persist collaborator row", "err", err)
			return fmt.Errorf("track collaborator: %w", err)
		}

	case tapc.RecordDeleteAction:
		actor := evt.Did
		rkey := evt.Rkey

		tracked, err := t.spindle.db.GetRepoCollaborator(actor, rkey)
		if err != nil {
			l.Info("skipping delete for unknown collaborator record")
			return nil
		}
		if err := t.spindle.e.RemoveCollaborator(tracked.Subject.String(), rbac.ThisServer, tracked.RepoDid.String()); err != nil {
			l.Error("failed to remove collaborator policy", "err", err)
			return fmt.Errorf("remove collaborator policy: %w", err)
		}
		if err := t.spindle.db.DeleteRepoCollaborator(actor, rkey); err != nil {
			l.Error("failed to delete collaborator row", "err", err)
			return fmt.Errorf("delete collaborator row: %w", err)
		}
	}
	return nil
}

func (s *Spindle) processPull(ctx context.Context, evt *tapc.RecordEventData) error {
	l := s.l.With("component", "ingester", "collection", evt.Collection, "did", evt.Did, "rkey", evt.Rkey)

	// only listen to live events
	if !evt.Live {
		l.Info("skipping backfill event", "event", evt.AtUri())
		return nil
	}

	switch evt.Action {
	case tapc.RecordCreateAction, tapc.RecordUpdateAction:
		record := tangled.RepoPull{}
		if err := json.Unmarshal(evt.Record, &record); err != nil {
			l.Error("invalid record", "err", err)
			return fmt.Errorf("parsing record: %w", err)
		}

		action := workflow.PullRequestActionOpened
		if evt.Action == tapc.RecordUpdateAction {
			action = workflow.PullRequestActionSynchronize
		}

		// for open/synchronize the event author is the pull record author.
		pullAuthor := evt.Did.String()

		appended := false
		if record.Target != nil {
			var err error
			appended, err = s.db.ObservePullRounds(
				syntax.DID(record.Target.Repo), evt.Rkey.String(), len(record.Rounds),
			)
			if err != nil {
				l.Warn("failed to record pull rounds", "err", err)
			}
		}
		switch {
		case evt.Action == tapc.RecordCreateAction:
			s.firePullWebhook(ctx, models.WebhookEventPullRequestCreated, "created", evt.Did, evt.Did, &record)
		case appended:
			s.firePullWebhook(ctx, models.WebhookEventPullRequestResubmitted, "resubmitted", evt.Did, evt.Did, &record)
		}

		return s.triggerPullRequestPipeline(ctx, l, pullAuthor, pullAuthor, evt.Rkey.String(), &record, action)
	case tapc.RecordDeleteAction:
		// no-op
	}
	return nil
}

// processPullStatus reacts to sh.tangled.repo.pull.status records, which record
// pull request state transitions (reopen/close/merge). Unlike the pull record
// itself, the status record only references the pull by AT-URI, so we resolve
// and fetch the pull record before building the trigger.
func (s *Spindle) processPullStatus(ctx context.Context, evt *tapc.RecordEventData) error {
	l := s.l.With("component", "ingester", "collection", evt.Collection, "did", evt.Did, "rkey", evt.Rkey)

	// only listen to live events
	if !evt.Live {
		l.Info("skipping backfill event", "event", evt.AtUri())
		return nil
	}

	// status records are append-only; only creation is meaningful
	if evt.Action != tapc.RecordCreateAction {
		return nil
	}

	record := tangled.RepoPullStatus{}
	if err := json.Unmarshal(evt.Record, &record); err != nil {
		l.Error("invalid record", "err", err)
		return fmt.Errorf("parsing record: %w", err)
	}

	action, ok := pullStatusAction(record.Status)
	if !ok {
		l.Info("ignoring pull status record: unknown status", "status", record.Status)
		return nil
	}

	pullUri, err := syntax.ParseATURI(record.Pull)
	if err != nil {
		l.Error("invalid pull at-uri in status record", "pull", record.Pull, "err", err)
		return nil
	}
	if pullUri.Collection().String() != tangled.RepoPullNSID {
		l.Info("ignoring pull status record: subject is not a pull", "collection", pullUri.Collection())
		return nil
	}

	pullDid := pullUri.Authority().String()
	pullRkey := pullUri.RecordKey().String()
	actorDid := evt.Did.String()

	pull, err := s.fetchPullRecord(ctx, pullDid, pullRkey)
	if err != nil {
		l.Error("failed to fetch pull record for status event", "pull", record.Pull, "err", err)
		return fmt.Errorf("fetch pull record: %w", err)
	}

	l = l.With("pull", record.Pull, "action", action, "actor", actorDid)

	if whEvent, ok := pullStatusWebhookEvent(record.Status); ok {
		s.firePullWebhook(ctx, whEvent, action, syntax.DID(pullDid), evt.Did, pull)
	}

	return s.triggerPullRequestPipeline(ctx, l, actorDid, pullDid, pullRkey, pull, action)
}

// pullStatusWebhookEvent maps a pull.status variant to its webhook event.
func pullStatusWebhookEvent(status string) (models.WebhookEvent, bool) {
	switch status {
	case tangled.RepoPullStatusOpen:
		return models.WebhookEventPullRequestReopened, true
	case tangled.RepoPullStatusClosed:
		return models.WebhookEventPullRequestClosed, true
	case tangled.RepoPullStatusMerged:
		return models.WebhookEventPullRequestMerged, true
	default:
		return "", false
	}
}

// firePullWebhook delivers a pull_request:* webhook for the target repo, if that
// repo is served by this spindle and has matching webhooks configured.
func (s *Spindle) firePullWebhook(ctx context.Context, event models.WebhookEvent, action string, pullAuthor, sender syntax.DID, record *tangled.RepoPull) {
	if record.Target == nil {
		return
	}
	repo, err := s.db.GetRepoByDid(syntax.DID(record.Target.Repo))
	if err != nil {
		// target repo is not served by this spindle; nothing to deliver
		return
	}
	if ban, err := s.db.IsBanned(repo.RepoDid, repo.Owner); err != nil {
		s.l.Warn("failed to check bans before firing webhook", "repo", repo.RepoDid, "err", err)
		return
	} else if ban != nil {
		return
	}
	s.wh.FirePullRequest(ctx, event, action, repo, record, pullAuthor, sender)
}

// pullStatusAction maps a sh.tangled.repo.pull.status variant to the
// corresponding pull_request trigger action. A status.open record is only ever
// written on reopen (initial creation emits no status record), so it maps to
// "reopened".
func pullStatusAction(status string) (string, bool) {
	switch status {
	case tangled.RepoPullStatusOpen:
		return workflow.PullRequestActionReopened, true
	case tangled.RepoPullStatusClosed:
		return workflow.PullRequestActionClosed, true
	case tangled.RepoPullStatusMerged:
		return workflow.PullRequestActionMerged, true
	default:
		return "", false
	}
}

// fetchPullRecord retrieves a sh.tangled.repo.pull record from its author's PDS.
func (s *Spindle) fetchPullRecord(ctx context.Context, did, rkey string) (*tangled.RepoPull, error) {
	ident, err := s.res.ResolveIdent(ctx, did)
	if err != nil || ident.Handle.IsInvalidHandle() {
		return nil, fmt.Errorf("failed to resolve pull owner: %w", err)
	}

	client := &indigoxrpc.Client{Host: ident.PDSEndpoint()}
	resp, err := comatproto.RepoGetRecord(ctx, client, "", tangled.RepoPullNSID, did, rkey)
	if err != nil {
		return nil, fmt.Errorf("fetching pull record: %w", err)
	}

	pull, ok := resp.Value.Val.(*tangled.RepoPull)
	if !ok {
		return nil, fmt.Errorf("record %s/%s is not a pull record", did, rkey)
	}
	return pull, nil
}

// isPullTriggerAuthorized reports whether a pull_request pipeline may be
// triggered on repoDid. The pull author must always have push access to the
// target repo; the event actor must either be the pull author or also have push
// access. For open/synchronize the actor and pull author are the same DID, so
// this reduces to the pull author's push check.
func (s *Spindle) isPullTriggerAuthorized(eventDid, pullDid, repoDid string) (bool, error) {
	pullHasPush, err := s.e.IsPushAllowed(pullDid, rbac.ThisServer, repoDid)
	if err != nil || !pullHasPush {
		return false, err
	}

	if eventDid == pullDid {
		return true, nil
	}

	return s.e.IsPushAllowed(eventDid, rbac.ThisServer, repoDid)
}

// triggerPullRequestPipeline builds and runs a pull_request-triggered pipeline
// for the given pull record. eventDid is the DID that authored the firehose
// event (the actor); pullDid/pullRkey identify the sh.tangled.repo.pull record
// (used as the pull author for the authorization check, and to fetch the patch
// blob of legacy round-based records); action is the pull_request lifecycle
// action carried into the trigger metadata for `types` matching.
func (s *Spindle) triggerPullRequestPipeline(ctx context.Context, l *slog.Logger, eventDid, pullDid, pullRkey string, record *tangled.RepoPull, action string) error {
	// ignore legacy records
	if record.Target == nil {
		l.Info("ignoring pull record: target repo is nil")
		return nil
	}

	// ignore patch-based and fork-based PRs
	if record.Source == nil || record.Source.Repo != nil {
		l.Info("ignoring pull record: not a branch-based pull request")
		return nil
	}

	// skip if target repo is unknown
	repo, err := s.db.GetRepoByDid(syntax.DID(record.Target.Repo))
	if err != nil {
		l.Warn("target repo is not ingested yet", "repo", record.Target.Repo, "err", err)
		return fmt.Errorf("target repo is unknown")
	}

	if ban, err := s.db.IsBanned(repo.RepoDid, repo.Owner); err != nil {
		return fmt.Errorf("checking bans: %w", err)
	} else if ban != nil {
		l.Warn("dropping pull trigger for banned repo", "repo", repo.RepoDid)
		return nil
	}

	// authorize the actor against the target repo
	allowed, err := s.isPullTriggerAuthorized(eventDid, pullDid, repo.RepoDid.String())
	if err != nil {
		return fmt.Errorf("authorizing pull-triggered pipeline: %w", err)
	}
	if !allowed {
		l.Warn("rejecting pull-triggered pipeline: actor is not authorized",
			"actor", eventDid, "author", pullDid, "repo", repo.RepoDid)
		return nil
	}

	var sourceSha string
	switch {
	case len(record.Versions) > 0:
		sourceSha = record.Versions[len(record.Versions)-1].Head
	case len(record.Rounds) > 0:
		// legacy patch-based record: the source rev only lives inside the patch blob
		latestSubmission, err := s.fetchLatestSubmission(ctx, pullDid, pullRkey, record)
		if err != nil {
			return err
		}
		sourceSha = latestSubmission.SourceRev
	default:
		l.Warn("skipping PR without versions or rounds")
		return nil
	}

	scheme := "https"
	if s.cfg.Server.Dev {
		scheme = "http"
	}
	client := &indigoxrpc.Client{Host: fmt.Sprintf("%s://%s", scheme, repo.Knot)}

	// fetch current default branch
	defaultBranch, _ := func(repo syntax.DID) (string, error) {
		defaultBranchOut, err := tangled.RepoGetDefaultBranch(ctx, client, repo.String())
		if err != nil {
			return "", err
		}
		return defaultBranchOut.Name, nil
	}(repo.RepoDid)

	compiler := workflow.Compiler{
		Trigger: tangled.Pipeline_TriggerMetadata{
			Kind:  string(workflow.TriggerKindPullRequest),
			Actor: &eventDid,
			PullRequest: &tangled.Pipeline_PullRequestTriggerData{
				Action:       &action,
				SourceBranch: record.Source.Branch,
				SourceSha:    sourceSha,
				TargetBranch: record.Target.Branch,
			},
			Repo: &tangled.Pipeline_TriggerRepo{
				Did:           repo.Owner.String(),
				Knot:          repo.Knot,
				Repo:          (*string)(&repo.Rkey),
				RepoDid:       (*string)(&repo.RepoDid),
				DefaultBranch: defaultBranch,
			},
		},
	}

	repoUri := s.newRepoCloneUrl(repo.Knot, repo.RepoDid)
	repoPath := s.newRepoPath(repo.RepoDid)

	// load workflow definitions from rev (without spindle context)
	rawPipeline, _, err := s.loadPipeline(ctx, repoUri, repoPath, sourceSha)
	if err != nil {
		// don't retry
		l.Error("failed loading pipeline", "err", err)
		return nil
	}
	if len(rawPipeline) == 0 {
		l.Info("no workflow definition find for the repo. skipping the event")
		return nil
	}
	tpl := compiler.Compile(compiler.Parse(rawPipeline))
	// TODO: pass compile error to workflow log
	for _, w := range compiler.Diagnostics.Errors {
		l.Error(w.String())
	}
	for _, w := range compiler.Diagnostics.Warnings {
		l.Warn(w.String())
	}
	if len(tpl.Workflows) == 0 {
		l.Info("no workflow matching trigger 'pull_request'. skipping the event")
		return nil
	}

	pipelineId := models.PipelineId(tid.TID())
	if err := s.createPipeline(pipelineId, tpl); err != nil {
		l.Error("failed to create pipeline event", "err", err)
		return nil
	}
	sourceRepo, err := s.resolvePipelineSourceRepo(ctx, tpl.TriggerMetadata)
	if err != nil {
		l.Error("failed resolving pipeline source repo", "err", err)
		return nil
	}
	err = s.processPipeline(ctx, repo.RepoDid, tpl, pipelineId, sourceRepo)
	if err != nil {
		// don't retry
		l.Error("failed processing pipeline", "err", err)
		return nil
	}
	return nil
}

func (t *Tap) bufferCollab(repoDid syntax.DID, evt *tapc.RecordEventData) {
	t.pendingMu.Lock()
	defer t.pendingMu.Unlock()
	list := t.pendingCollabs[repoDid]
	list = append(list, pendingCollabEvent{evt: evt, at: time.Now()})
	if len(list) > maxPendingPerRepo {
		list = list[len(list)-maxPendingPerRepo:]
	}
	t.pendingCollabs[repoDid] = list
}

func (t *Tap) drainPendingCollabs(ctx context.Context, repoDid syntax.DID) {
	t.pendingMu.Lock()
	list := t.pendingCollabs[repoDid]
	delete(t.pendingCollabs, repoDid)
	t.pendingMu.Unlock()
	if len(list) == 0 {
		return
	}
	cutoff := time.Now().Add(-pendingCollabTTL)
	for _, p := range list {
		if p.at.Before(cutoff) {
			continue
		}
		if err := t.processNewer(ctx, p.evt, t.processCollaborator); err != nil {
			t.logger.Warn("replaying buffered collaborator failed", "repo", repoDid, "rkey", p.evt.Rkey, "err", err)
		}
	}
}

func (t *Tap) purgePendingCollabsLoop(ctx context.Context) {
	ticker := time.NewTicker(pendingCollabTTL / 2)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			t.purgeStalePendingCollabs()
		}
	}
}

func (t *Tap) purgeStalePendingCollabs() {
	cutoff := time.Now().Add(-pendingCollabTTL)
	t.pendingMu.Lock()
	defer t.pendingMu.Unlock()
	expired := 0
	for did, list := range t.pendingCollabs {
		kept := list[:0]
		for _, p := range list {
			if !p.at.Before(cutoff) {
				kept = append(kept, p)
			} else {
				expired++
			}
		}
		if len(kept) == 0 {
			delete(t.pendingCollabs, did)
		} else {
			t.pendingCollabs[did] = kept
		}
	}
	if expired > 0 {
		t.logger.Warn("expired buffered collaborator events without matching repo arrival", "count", expired, "ttl", pendingCollabTTL)
	}
}

func (s *Spindle) fetchLatestSubmission(ctx context.Context, did, rkey string, record *tangled.RepoPull) (*avmodels.PullSubmission, error) {
	// resolve the PR owner's identity to fetch the blob from their PDS
	prOwnerIdent, err := s.res.ResolveIdent(ctx, did)
	if err != nil || prOwnerIdent.Handle.IsInvalidHandle() {
		return nil, fmt.Errorf("failed to resolve PR owner handle: %w", err)
	}

	if len(record.Rounds) == 0 {
		return nil, fmt.Errorf("failed to fetch latest submission, no rounds in record")
	}

	roundNumber := len(record.Rounds) - 1
	round := record.Rounds[roundNumber]

	// fetch the blob from the PR owner's PDS
	prOwnerPds := prOwnerIdent.PDSEndpoint()
	blobUrl, err := url.Parse(fmt.Sprintf("%s/xrpc/com.atproto.sync.getBlob", prOwnerPds))
	if err != nil {
		return nil, fmt.Errorf("failed to construct blob URL: %w", err)
	}
	q := blobUrl.Query()
	q.Set("cid", round.PatchBlob.Ref.String())
	q.Set("did", did)
	blobUrl.RawQuery = q.Encode()

	req, err := http.NewRequestWithContext(ctx, http.MethodGet, blobUrl.String(), nil)
	if err != nil {
		return nil, fmt.Errorf("failed to create blob request: %w", err)
	}
	req.Header.Set("Content-Type", "application/json")

	blobResp, err := guardedBlobClient.Do(req)
	if err != nil {
		return nil, fmt.Errorf("failed to fetch blob: %w", err)
	}
	defer blobResp.Body.Close()

	latestSubmission, err := avmodels.PullSubmissionFromRecord(did, rkey, roundNumber, round, blobResp.Body)
	if err != nil {
		return nil, fmt.Errorf("failed to parse submission: %w", err)
	}

	return latestSubmission, nil
}
