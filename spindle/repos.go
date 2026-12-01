package spindle

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"log/slog"
	"os"
	"slices"
	"strings"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/internal/repoaccess"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/spindle/observability"
	"tangled.org/core/tapc"
)

// knot and pds reads stay outside the lock, otherwise a hung knot blocks the repo
func (s *Spindle) ensureRepo(ctx context.Context, k knotclient.Knot, did syntax.DID) (*db.Repo, error) {
	return s.ensureRepoWithDeclaration(ctx, k, did, nil)
}

func (s *Spindle) ConfirmDeclaration(ctx context.Context, proof repoaccess.PendingDeclaration) error {
	pending, err := proof.Repo()
	if err != nil {
		return err
	}
	k, err := s.knots.AuthorityKnot(ctx, pending.RepoDid)
	if err != nil {
		return err
	}
	if k.Host != pending.Knot {
		return repoaccess.ErrRefused
	}
	repo, err := s.ensureRepoWithDeclaration(ctx, k, pending.RepoDid, &proof)
	if err != nil {
		return err
	}
	if repo == nil {
		return repoaccess.ErrRefused
	}
	return nil
}

func (s *Spindle) ensureRepoWithDeclaration(ctx context.Context, k knotclient.Knot, repoDid syntax.DID, pending *repoaccess.PendingDeclaration) (repo *db.Repo, err error) {
	turn := s.beginTurn(repoDid)
	l := s.l.With("repo", repoDid, "knot", k.Host)

	// if a later turn already wrote, we return what it left
	// only db work goes in fn, cleanup runs after the lock is gone
	settle := func(fn func() (cleanup func() error, err error)) (*db.Repo, error) {
		var cleanup func() error
		applied, err := turn.apply(func() (err error) {
			cleanup, err = fn()
			return err
		})
		if err != nil {
			return nil, err
		}
		if !applied {
			return s.servedRepo(repoDid)
		}
		if cleanup != nil {
			return nil, cleanup()
		}
		return nil, nil
	}

	manifest, src, err := s.knots.ReadManifest(ctx, k, repoDid, s.cfg.Server.FosterKnot)
	if pending != nil {
		candidate, proofErr := pending.Repo()
		if proofErr != nil {
			return nil, proofErr
		}
		if err != nil {
			return nil, err
		}
		if src != k || manifest.Spindle == nil || *manifest.Spindle != s.cfg.Server.Did().String() || manifest.Declaration == nil || manifest.Declaration.Owner != candidate.Owner.String() {
			return nil, repoaccess.ErrRefused
		}
	}
	if errors.Is(err, knotclient.ErrNotFound) {
		deleted, err := s.knots.RepoDeleted(ctx, k, repoDid)
		if err != nil && !errors.Is(err, knotclient.ErrNotFound) {
			return nil, fmt.Errorf("reading status of %s: %w", repoDid, err)
		}
		return settle(func() (func() error, error) { return s.dropMissingRepo(ctx, k, repoDid, deleted) })
	}
	if err != nil {
		return nil, fmt.Errorf("reading manifest of %s: %w", repoDid, err)
	}
	if manifest.Visibility != nil && *manifest.Visibility != "public" && *manifest.Visibility != "private" {
		return nil, errors.New("unknown manifest visibility")
	}
	private := isPrivate(&manifest)
	if private && src != k {
		return nil, knotclient.ErrNotFound
	}
	visibility := observability.VisibilityFromPrivate(&private)
	observability.SetRequestVisibility(ctx, visibility)
	l = l.With(observability.VisibilityKey, visibility)
	if private {
		if _, err := turn.apply(func() error { return s.db.SetRepoPrivate(repoDid, true) }); err != nil {
			return nil, fmt.Errorf("recording visibility of %s: %w", repoDid, err)
		}
	}
	if manifest.Spindle == nil || *manifest.Spindle != s.cfg.Server.Did().String() {
		return settle(func() (func() error, error) { return s.forgetRepo(ctx, repoDid, "manifest names another spindle") })
	}
	owner, name, rkey, err := manifestIdentity(&manifest)
	if err != nil {
		l.Warn("ignoring manifest", "err", err)
		reason := err.Error()
		return settle(func() (func() error, error) { return s.forgetRepo(ctx, repoDid, reason) })
	}

	retainPublic := func() (*db.Repo, error) {
		if private {
			return nil, nil
		}
		_, err := turn.apply(func() error {
			stored, err := s.db.GetRepoByDid(repoDid)
			if errors.Is(err, sql.ErrNoRows) {
				return nil
			}
			if err != nil {
				return err
			}
			marked, err := s.db.IsRepoPrivate(repoDid)
			if err != nil {
				return err
			}
			if marked || stored.Owner != owner || stored.Knot != k.Host {
				return nil
			}
			return s.db.ConfirmPublicRepo(*stored)
		})
		return nil, err
	}

	// private repos have no pds declaration, the owner tells us with declareRepo
	if private && pending == nil {
		declarer, err := s.db.RepoDeclarer(repoDid)
		if err != nil {
			return nil, fmt.Errorf("reading who declared %s: %w", repoDid, err)
		}
		if declarer != owner {
			l.Info("owner hasn't declared this private repo to us, keeping it as it is", "owner", owner, "declarer", declarer)
			return nil, nil
		}
	} else if !private {
		declared, err := s.pdsDeclaredRepo(ctx, owner, rkey.String())
		switch {
		case errors.Is(err, knotclient.ErrNotFound):
			// a rename can leave no declaration for a bit, forgetting would lose the old name
			l.Info("owner has no declaration for this repo yet, keeping it as it is", "owner", owner, "rkey", rkey)
			return retainPublic()
		case err != nil:
			return nil, fmt.Errorf("reading declaration %s/%s: %w", owner, rkey, err)
		case declared != repoDid:
			l.Warn("owner's declaration points at another repo", "owner", owner, "rkey", rkey, "declared", declared)
			return settle(func() (func() error, error) {
				return s.forgetRepo(ctx, repoDid, "owner's declaration points elsewhere")
			})
		}
	}

	if ban, err := s.db.IsBanned(repoDid, owner); err != nil {
		return nil, fmt.Errorf("checking bans: %w", err)
	} else if ban != nil {
		l.Warn("refusing banned repo", "owner", owner)
		return settle(func() (func() error, error) { return s.claimWipeIfRows(ctx, repoDid, "banned") })
	}
	enrolled, err := db.Enrolls(s.db, &s.cfg.Server, owner)
	if err != nil {
		return nil, fmt.Errorf("checking enrollment: %w", err)
	}
	if !enrolled {
		l.Warn("rejecting repo: owner isn't admitted", "owner", owner)
		return retainPublic()
	}

	var desired map[syntax.DID]struct{}
	if pending != nil {
		desired, err = s.fetchCollaborators(ctx, src, repoDid)
		if err != nil {
			return nil, err
		}
	}
	repo = &db.Repo{Knot: k.Host, Owner: owner, Rkey: rkey, RepoDid: repoDid, Name: name, CreatedAt: manifest.CreatedAt}
	var banned bool
	var wipe func() error
	applied, err := turn.apply(func() error {
		err := s.registerRepo(ctx, l, repo)
		if errors.Is(err, errBanned) {
			banned = true
			wipe, err = s.claimWipeIfRows(ctx, repoDid, "banned")
		}
		return err
	})
	switch {
	case errors.Is(err, errWiping):
		return nil, nil
	case err != nil:
		return nil, err
	case banned:
		if wipe != nil {
			return nil, wipe()
		}
		return nil, nil
	case !applied:
		if pending != nil {
			return nil, repoaccess.ErrRefused
		}
		return s.servedRepo(repoDid)
	}
	if pending == nil {
		desired, err = s.fetchCollaborators(ctx, src, repoDid)
		if err != nil {
			return repo, err
		}
	}
	enrolledTurn, err := turn.apply(func() error {
		if err := s.applyCollaborators(repoDid, desired); err != nil {
			return err
		}
		if !private {
			if err := s.db.ConfirmPublicRepo(*repo); err != nil {
				return err
			}
			if err := s.db.SetRepoPrivate(repoDid, false); err != nil {
				return err
			}
		}
		if pending != nil {
			if _, err := pending.Repo(); err != nil {
				return err
			}
			return s.db.DeclareRepo(repoDid, owner)
		}
		return nil
	})
	if pending != nil && !enrolledTurn && err == nil {
		return nil, repoaccess.ErrRefused
	}
	return repo, err
}

func isPrivate(m *org_tangled.RepoManifest) bool {
	return m.Visibility != nil && *m.Visibility == "private"
}

func manifestIdentity(m *org_tangled.RepoManifest) (owner syntax.DID, name string, rkey syntax.RecordKey, err error) {
	if m.Declaration == nil {
		return "", "", "", errors.New("manifest has no declaration")
	}
	if owner, err = syntax.ParseDID(m.Declaration.Owner); err != nil {
		return "", "", "", fmt.Errorf("manifest owner %q is malformed: %w", m.Declaration.Owner, err)
	}
	name = m.Declaration.Name
	if rkey, err = syntax.ParseRecordKey(strings.ToLower(name)); err != nil {
		return "", "", "", fmt.Errorf("manifest name %q is malformed: %w", name, err)
	}
	return owner, name, rkey, nil
}

var (
	errBanned = errors.New("owner is banned")
	errWiping = errors.New("repo is being wiped")
)

// same repo did under a new owner or rkey is a transfer or rename, so the old rows go
func (s *Spindle) registerRepo(ctx context.Context, l *slog.Logger, repo *db.Repo) error {
	if wiping, err := s.db.WipeExists(repo.RepoDid); err != nil {
		return fmt.Errorf("checking for a wipe: %w", err)
	} else if wiping {
		return errWiping
	}
	rows, err := s.db.ReposByDid(repo.RepoDid)
	if err != nil {
		return fmt.Errorf("looking up repo rows: %w", err)
	}
	same := func(r db.Repo) bool { return r.Owner == repo.Owner && r.Rkey == repo.Rkey }
	stale := slices.DeleteFunc(slices.Clone(rows), same)
	var prior *db.Repo
	i := slices.IndexFunc(rows, same)
	known := i >= 0
	if known {
		prior = &rows[i]
	} else if len(stale) > 0 {
		prior = &stale[0]
	}

	// bans don't take the repo lock, so one can land right after this check
	if ban, err := s.db.IsBanned(repo.RepoDid, repo.Owner); err != nil {
		return fmt.Errorf("checking bans: %w", err)
	} else if ban != nil {
		return errBanned
	}
	if err := s.db.AddRepo(*repo); err != nil {
		return fmt.Errorf("add repo: %w", err)
	}

	// the migrations read the old rows, so the stale ones get deleted after
	if !known {
		migrateLegacyRepoSecrets(ctx, s.db, s.vault, l, repo.Owner, repo.Name, repo.Rkey, repo.RepoDid)
	}
	for _, r := range stale {
		if err := s.db.DeleteRepoByOwnerRkey(r.Owner, r.Rkey); err != nil {
			l.Warn("dropping stale repo row failed", "owner", r.Owner, "rkey", r.Rkey, "err", err)
		}
		if r.Owner != repo.Owner {
			if err := s.releaseOwnerInterest(ctx, r.Owner); err != nil {
				l.Warn("releasing stale owner interest failed", "owner", r.Owner, "err", err)
			}
		}
	}

	if s.jc != nil {
		s.jc.AddDid(repo.Owner.String())
	}
	if prior != nil && prior.Name != "" && prior.Name != repo.Name {
		l.Info("repo renamed, firing webhook", "old", prior.Name, "new", repo.Name)
		s.wh.FireRename(ctx, repo.Owner, repo, prior.Name, repo.Name)
	}
	if !known && s.scheduler != nil {
		// cloning for schedules is slow, so don't block the caller or the repo lock
		go func() {
			if err := s.scheduler.RefreshRepo(context.WithoutCancel(ctx), *repo); err != nil {
				l.Warn("failed to refresh repository schedules", "err", err)
			}
		}()
	}
	return nil
}

func (s *Spindle) fetchCollaborators(ctx context.Context, k knotclient.Knot, repoDid syntax.DID) (map[syntax.DID]struct{}, error) {
	l := s.l.With("repo", repoDid)
	rkeys, err := s.knots.ListRecordKeys(ctx, k, repoDid, org_tangled.GraphCollaboratorNSID)
	if err != nil {
		return nil, fmt.Errorf("listing collaborators of %s: %w", repoDid, err)
	}
	desired := make(map[syntax.DID]struct{}, len(rkeys))
	for _, rkey := range rkeys {
		subject, err := syntax.ParseDID(rkey)
		if err != nil {
			l.Info("skipping collaborator with a malformed did", "rkey", rkey)
			continue
		}
		desired[subject] = struct{}{}
	}
	return desired, nil
}

func (s *Spindle) applyCollaborators(repoDid syntax.DID, desired map[syntax.DID]struct{}) error {
	l := s.l.With("repo", repoDid)
	tracked, err := s.db.ListCollaboratorsByRepoDid(repoDid)
	if err != nil {
		return err
	}

	var errs []error
	have := make(map[syntax.DID]struct{}, len(tracked))
	for _, c := range tracked {
		// skip owner-keyed rows because IsProjectedCollaborator only matches repo-keyed ones
		if c.OwnerDid == repoDid && c.Rkey.String() == c.Subject.String() {
			have[c.Subject] = struct{}{}
		}
		if _, ok := desired[c.Subject]; ok {
			continue
		}
		if err := s.db.DeleteRepoCollaboratorBySubjectRepo(c.Subject, repoDid); err != nil {
			errs = append(errs, fmt.Errorf("remove collaborator %s: %w", c.Subject, err))
			continue
		}
		l.Info("removed collaborator", "subject", c.Subject)
	}
	for subject := range desired {
		if _, ok := have[subject]; ok {
			continue
		}
		if err := s.db.AddKnotCollaborator(repoDid, subject); err != nil {
			errs = append(errs, fmt.Errorf("add collaborator %s: %w", subject, err))
			continue
		}
		l.Info("added collaborator", "subject", subject)
	}
	return errors.Join(errs...)
}

// access goes first, the clone is removed after the lock is released
func (s *Spindle) forgetRepo(ctx context.Context, repoDid syntax.DID, reason string) (cleanup func() error, err error) {
	rows, err := s.db.ReposByDid(repoDid)
	if err != nil {
		return nil, fmt.Errorf("looking up repo rows: %w", err)
	}
	if len(rows) == 0 {
		return nil, nil
	}
	l := s.l.With("repo", repoDid, "reason", reason)
	l.Warn("no longer serving repo, keeping its secrets and history")

	if err := s.revokeRepoAccess(ctx, repoDid); err != nil {
		return nil, fmt.Errorf("forgetting %s: %w", repoDid, err)
	}
	if err := s.db.DeleteReposByDid(repoDid); err != nil {
		return nil, err
	}
	return func() error {
		for _, r := range rows {
			if err := s.releaseOwnerInterest(ctx, r.Owner); err != nil {
				l.Warn("releasing owner interest failed", "owner", r.Owner, "err", err)
			}
		}
		return os.RemoveAll(s.newRepoPath(repoDid))
	}, nil
}

func (s *Spindle) dropMissingRepo(ctx context.Context, k knotclient.Knot, repoDid syntax.DID, deleted bool) (cleanup func() error, err error) {
	rows, err := s.db.ReposByDid(repoDid)
	if err != nil {
		return nil, fmt.Errorf("looking up repo rows: %w", err)
	}
	if len(rows) > 0 && !slices.ContainsFunc(rows, func(r db.Repo) bool { return r.Knot == k.Host }) {
		s.l.Warn("not dropping, the knot that lost the manifest isn't the stored one", "repo", repoDid, "knot", k.Host, "stored", rows[0].Knot)
		return nil, nil
	}
	if !deleted {
		if len(rows) == 0 {
			return nil, nil
		}
		return s.forgetRepo(ctx, repoDid, "manifest missing on the knot")
	}
	// rows can be gone after a move, but the data still needs a wipe
	if wiping, err := s.db.WipeExists(repoDid); wiping || err != nil {
		return nil, err
	}
	return s.claimWipeWithCleanup(ctx, repoDid, rows, "repo deleted on the knot")
}

// a missing declaration comes back as knotclient.ErrNotFound
func (s *Spindle) pdsDeclaredRepo(ctx context.Context, owner syntax.DID, rkey string) (syntax.DID, error) {
	pds, err := s.pdsOf(ctx, owner)
	if err != nil {
		return "", err
	}
	declared, err := s.declaredRepoAt(ctx, pds, owner, rkey)
	if errors.Is(err, knotclient.ErrNotFound) && s.cfg.Server.LiarPds != "" {
		liar, ok := knotclient.PdsAt(s.cfg.Server.LiarPds)
		if !ok {
			return "", fmt.Errorf("liar pds %q isn't a usable url", s.cfg.Server.LiarPds)
		}
		return s.declaredRepoAt(ctx, liar, owner, rkey)
	}
	return declared, err
}

func (s *Spindle) declaredRepoAt(ctx context.Context, pds knotclient.Pds, owner syntax.DID, rkey string) (syntax.DID, error) {
	var declaration org_tangled.RepoDeclaration
	if err := s.knots.PdsRecord(ctx, pds, owner, org_tangled.RepoDeclarationNSID, rkey, &declaration); err != nil {
		return "", err
	}
	return syntax.ParseDID(declaration.Repo)
}

// reads from the knot, since the firehose can lag behind an xrpc call. callers for the same repo
// wait on one refresh instead of returning on a write that is still going
func (s *Spindle) RefreshRepo(ctx context.Context, repoDid syntax.DID) error {
	flight := s.refreshes.DoChan(repoDid.String(), func() (any, error) {
		return nil, s.refreshRepo(context.WithoutCancel(ctx), repoDid)
	})
	select {
	case done := <-flight:
		return done.Err
	case <-ctx.Done():
		return ctx.Err()
	}
}

func (s *Spindle) refreshRepo(ctx context.Context, repoDid syntax.DID) error {
	// a mark landing mid-refresh bumps the epoch, and clearAt only clears when it hasn't moved
	epoch, err := s.db.RepoRetryEpoch(repoDid)
	if err != nil {
		s.l.Error("reading a repo retry", "repo", repoDid, "err", err)
		epoch = -1
	}
	k, err := s.knots.KnotOf(ctx, repoDid)
	if err != nil {
		return fmt.Errorf("finding the knot of %s: %w", repoDid, err)
	}
	if _, err := s.ensureRepo(ctx, k, repoDid); err != nil {
		return err
	}
	if err := s.retries.clearAt(s.db, repoDid, epoch); err != nil {
		s.l.Error("clearing a repo retry", "repo", repoDid, "err", err)
	}
	return nil
}

// a live event won't come again, so a failed refresh has to go in the retry set
func (s *Spindle) refreshForEvent(ctx context.Context, rec *tapc.RecordEventData, repoDid syntax.DID) error {
	if markOnly(ctx) {
		return s.markRepo(repoDid)
	}
	err := s.RefreshRepo(ctx, repoDid)
	// no knot means no retry, waiting won't add one
	if err != nil && rec.Live && ctx.Err() == nil && !errors.Is(err, knotclient.ErrNoKnot) {
		s.failRepoRefresh(repoDid)
	}
	return err
}

func (s *Spindle) knowsRepo(repoDid syntax.DID) (bool, error) {
	rows, err := s.db.ReposByDid(repoDid)
	return len(rows) > 0, err
}
