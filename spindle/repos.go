package spindle

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net/url"
	"os"
	"slices"
	"strings"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/rbac"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/knotclient"
	"tangled.org/core/tapc"
)

// a nil repo isn't served here, and since events only say something changed this always
// rereads the knot and the owner's pds. those reads come before the lock, which only covers
// what gets written, so a knot that hangs can't hold up anything else on this repo
func (s *Spindle) ensureRepo(ctx context.Context, k knotclient.Knot, repoDid syntax.DID) (repo *db.Repo, err error) {
	turn := s.beginTurn(repoDid)
	l := s.l.With("repo", repoDid, "knot", k.Host)

	// a turn that started later and already wrote has seen newer state, so the repo is whatever it left
	settle := func(fn func() error) (*db.Repo, error) {
		applied, err := turn.apply(fn)
		if err != nil || applied {
			return nil, err
		}
		return s.servedRepo(repoDid)
	}

	var manifest org_tangled.RepoManifest
	err = s.knots.GetRecord(ctx, k, repoDid, org_tangled.RepoManifestNSID, knotclient.ManifestRkey, &manifest)
	if errors.Is(err, knotclient.ErrNotFound) {
		return settle(func() error { return s.wipeIfStoredKnot(ctx, k, repoDid) })
	}
	if err != nil {
		return nil, fmt.Errorf("reading manifest of %s: %w", repoDid, err)
	}
	if manifest.Spindle == nil || *manifest.Spindle != s.cfg.Server.Did().String() {
		return settle(func() error { return s.forgetRepo(ctx, repoDid, "manifest names another spindle") })
	}
	owner, name, rkey, err := manifestIdentity(&manifest)
	if err != nil {
		l.Warn("ignoring manifest", "err", err)
		reason := err.Error()
		return settle(func() error { return s.forgetRepo(ctx, repoDid, reason) })
	}

	// the knot says who owns it, but only the owner's pds can confirm that
	declared, err := s.pdsDeclaredRepo(ctx, owner, rkey.String())
	switch {
	case errors.Is(err, knotclient.ErrNotFound):
		// a rename can leave no declaration for a bit, and forgetting here loses the old name
		l.Info("owner has no declaration for this repo yet, keeping it as it is", "owner", owner, "rkey", rkey)
		return nil, nil
	case err != nil:
		return nil, fmt.Errorf("reading declaration %s/%s: %w", owner, rkey, err)
	case declared != repoDid:
		l.Warn("owner's declaration points at another repo", "owner", owner, "rkey", rkey, "declared", declared)
		return settle(func() error { return s.forgetRepo(ctx, repoDid, "owner's declaration points elsewhere") })
	}

	if ban, err := s.db.IsBanned(repoDid, owner); err != nil {
		return nil, fmt.Errorf("checking bans: %w", err)
	} else if ban != nil {
		l.Warn("refusing banned repo", "owner", owner)
		return settle(func() error { return s.wipeRepo(ctx, repoDid, "banned") })
	}
	enrolled, err := db.Enrolls(s.db, &s.cfg.Server, owner)
	if err != nil {
		return nil, fmt.Errorf("checking enrollment: %w", err)
	}
	if !enrolled {
		l.Warn("rejecting repo: owner isn't admitted", "owner", owner)
		return nil, nil
	}

	repo = &db.Repo{Knot: k.Host, Owner: owner, Rkey: rkey, RepoDid: repoDid, Name: name, CreatedAt: manifest.CreatedAt}
	var banned bool
	applied, err := turn.apply(func() error {
		err := s.registerRepo(ctx, l, repo)
		if errors.Is(err, errBanned) {
			banned = true
			return s.wipeRepo(ctx, repoDid, "banned")
		}
		return err
	})
	switch {
	case err != nil:
		return nil, err
	case banned:
		return nil, nil
	case !applied:
		return s.servedRepo(repoDid)
	}
	desired, err := s.fetchCollaborators(ctx, k, repoDid)
	if err != nil {
		return repo, err
	}
	_, err = turn.apply(func() error { return s.applyCollaborators(repoDid, desired) })
	return repo, err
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

var errBanned = errors.New("owner is banned")

// same repo did under a new owner or rkey is a transfer or rename, so the old rows go
func (s *Spindle) registerRepo(ctx context.Context, l *slog.Logger, repo *db.Repo) error {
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
	if err := s.e.AddRepo(repo.Owner.String(), rbac.ThisServer, repo.RepoDid.String()); err != nil {
		return fmt.Errorf("add repo policy: %w", err)
	}
	if err := s.db.AddRepo(*repo); err != nil {
		return fmt.Errorf("add repo: %w", err)
	}

	// the migrations read the old rows, so the stale ones get deleted after
	if !known {
		migrateLegacyRepoSecrets(ctx, s.db, s.vault, l, repo.Owner, repo.Name, repo.Rkey, repo.RepoDid)
		migrateLegacyRepoCasbin(ctx, s.db, s.e, l, repo.Owner, repo.Name, repo.Rkey, repo.RepoDid)
	}
	for _, r := range stale {
		if err := s.db.DeleteRepoByOwnerRkey(r.Owner, r.Rkey); err != nil {
			l.Warn("dropping stale repo row failed", "owner", r.Owner, "rkey", r.Rkey, "err", err)
		}
		if r.Owner != repo.Owner {
			if err := s.e.RemoveRepo(r.Owner.String(), rbac.ThisServer, repo.RepoDid.String()); err != nil {
				l.Warn("dropping stale owner policy failed", "owner", r.Owner, "err", err)
			}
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
		have[c.Subject] = struct{}{}
		if _, ok := desired[c.Subject]; ok {
			continue
		}
		if err := s.e.RemoveCollaborator(c.Subject.String(), rbac.ThisServer, repoDid.String()); err != nil {
			errs = append(errs, fmt.Errorf("remove collaborator policy %s: %w", c.Subject, err))
			continue
		}
		if err := s.db.DeleteRepoCollaboratorBySubjectRepo(c.Subject, repoDid); err != nil {
			errs = append(errs, err)
			continue
		}
		l.Info("removed collaborator", "subject", c.Subject)
	}
	for subject := range desired {
		if _, ok := have[subject]; ok {
			continue
		}
		// the row goes first because removal only walks rows, a policy without one could never be revoked
		if err := s.db.AddKnotCollaborator(repoDid, subject); err != nil {
			errs = append(errs, fmt.Errorf("track collaborator %s: %w", subject, err))
			continue
		}
		if err := s.e.AddCollaborator(subject.String(), rbac.ThisServer, repoDid.String()); err != nil {
			errs = append(errs, fmt.Errorf("add collaborator policy %s: %w", subject, err))
			// a row left behind would make the next sync think the policy is there
			if err := s.db.DeleteRepoCollaboratorBySubjectRepo(subject, repoDid); err != nil {
				errs = append(errs, err)
			}
			continue
		}
		l.Info("added collaborator", "subject", subject)
	}
	return errors.Join(errs...)
}

// secrets and history stay, nothing can rebuild them once the repo is forgotten
func (s *Spindle) forgetRepo(ctx context.Context, repoDid syntax.DID, reason string) error {
	rows, err := s.db.ReposByDid(repoDid)
	if err != nil {
		return fmt.Errorf("looking up repo rows: %w", err)
	}
	if len(rows) == 0 {
		return nil
	}
	l := s.l.With("repo", repoDid, "reason", reason)
	l.Warn("no longer serving repo, keeping its secrets and history")

	var errs []error
	collabs, err := s.db.ListCollaboratorsByRepoDid(repoDid)
	errs = append(errs, err)
	for _, c := range collabs {
		errs = append(errs, s.e.RemoveCollaborator(c.Subject.String(), rbac.ThisServer, repoDid.String()))
	}
	errs = append(errs, s.db.DeleteRepoCollaboratorsByRepoDid(repoDid))
	for _, r := range rows {
		errs = append(errs, s.e.RemoveRepo(r.Owner.String(), rbac.ThisServer, repoDid.String()))
	}
	if s.scheduler != nil {
		errs = append(errs, s.scheduler.RemoveRepo(ctx, repoDid.String()))
	}
	errs = append(errs, os.RemoveAll(s.newRepoPath(repoDid)))
	if err := errors.Join(errs...); err != nil {
		// on failure the rows stay, so the next sync retries
		return fmt.Errorf("forgetting %s: %w", repoDid, err)
	}
	if err := s.db.DeleteReposByDid(repoDid); err != nil {
		return err
	}
	for _, r := range rows {
		if err := s.releaseOwnerInterest(ctx, r.Owner); err != nil {
			l.Warn("releasing owner interest failed", "owner", r.Owner, "err", err)
		}
	}
	return nil
}

// WipeRepo deletes secrets even with no rows, so check the rows first
func (s *Spindle) wipeRepo(ctx context.Context, repoDid syntax.DID, reason string) error {
	rows, err := s.db.ReposByDid(repoDid)
	if err != nil {
		return fmt.Errorf("looking up repo rows: %w", err)
	}
	if len(rows) == 0 {
		return nil
	}
	return s.WipeRepo(context.WithoutCancel(ctx), repoDid, reason)
}

// a knot without the repo yet also says not found, so only the stored knot counts
func (s *Spindle) wipeIfStoredKnot(ctx context.Context, k knotclient.Knot, repoDid syntax.DID) error {
	rows, err := s.db.ReposByDid(repoDid)
	if err != nil {
		return fmt.Errorf("looking up repo rows: %w", err)
	}
	if !slices.ContainsFunc(rows, func(r db.Repo) bool { return r.Knot == k.Host }) {
		if len(rows) > 0 {
			s.l.Warn("not wiping, the knot that lost the manifest isn't the stored one", "repo", repoDid, "knot", k.Host, "stored", rows[0].Knot)
		}
		return nil
	}
	return s.wipeRepo(ctx, repoDid, "manifest gone from the knot")
}

// a missing declaration comes back as knotclient.ErrNotFound
func (s *Spindle) pdsDeclaredRepo(ctx context.Context, owner syntax.DID, rkey string) (syntax.DID, error) {
	ident, err := s.res.ResolveIdent(ctx, owner.String())
	if err != nil {
		return "", fmt.Errorf("resolving %s: %w", owner, err)
	}
	endpoint, err := url.Parse(ident.PDSEndpoint())
	if err != nil || endpoint.Host == "" {
		return "", fmt.Errorf("%s has no usable pds endpoint", owner)
	}
	var declaration org_tangled.RepoDeclaration
	err = s.knots.GetRecord(ctx, knotclient.Knot{Host: endpoint.Host, Scheme: endpoint.Scheme}, owner, org_tangled.RepoDeclarationNSID, rkey, &declaration)
	if err != nil {
		return "", err
	}
	return syntax.ParseDID(declaration.Repo)
}

// always reads from the knot, for xrpc calls the firehose hasn't caught up to
func (s *Spindle) RefreshRepo(ctx context.Context, repoDid syntax.DID) error {
	// a mark that lands while this runs bumps the epoch, so the row has to outlive this refresh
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
	// a did with no knot won't grow one by waiting
	if err != nil && rec.Live && ctx.Err() == nil && !errors.Is(err, knotclient.ErrNoKnot) {
		s.failRepoRefresh(repoDid)
	}
	return err
}

func (s *Spindle) knowsRepo(repoDid syntax.DID) (bool, error) {
	rows, err := s.db.ReposByDid(repoDid)
	return len(rows) > 0, err
}
