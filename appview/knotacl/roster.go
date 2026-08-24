package knotacl

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"log/slog"
	"slices"
	"sync"
	"time"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"golang.org/x/sync/singleflight"

	"tangled.org/core/appview/db"
	"tangled.org/core/appview/models"
	"tangled.org/core/orm"
)

const (
	reconcileTTL     = 5 * time.Minute
	reconcileBackoff = 15 * time.Second
)

var errReconcileBackoff = errors.New("reconcile suppressed during backoff")

type scopeState struct {
	mu       sync.Mutex
	failedAt time.Time
	refs     int
}

type roster struct {
	store *db.DB
	src   lister
	ttl   time.Duration
	now   func() time.Time
	log   *slog.Logger
	group singleflight.Group

	mu     sync.Mutex
	scopes map[string]*scopeState
}

func newRoster(store *db.DB, src lister, ttl time.Duration, now func() time.Time, logger *slog.Logger) *roster {
	if now == nil {
		now = time.Now
	}
	if logger == nil {
		logger = slog.Default()
	}
	return &roster{
		store:  store,
		src:    src,
		ttl:    ttl,
		now:    now,
		log:    logger,
		scopes: map[string]*scopeState{},
	}
}

func (r *roster) GetKnotMembers(ctx context.Context, host string) ([]string, error) {
	return r.serve(ctx, memberScope(host),
		func() error {
			return r.reconcile(memberScope(host),
				func() ([]string, error) { return r.src.GetKnotMembers(ctx, host) },
				func(tx *sql.Tx) error { return db.RemoveKnotMember(tx, orm.FilterEq("domain", host)) },
				func(tx *sql.Tx, did syntax.DID) error {
					return db.AddKnotMember(tx, models.KnotMember{Domain: host, Subject: did})
				},
				func(subject string, perr error) {
					r.log.Warn("dropping malformed member DID from reconcile", "host", host, "subject", subject, "error", perr)
				},
			)
		},
		func() ([]string, error) {
			rows, err := db.GetKnotMembers(r.store, orm.FilterEq("domain", host))
			if err != nil {
				return nil, err
			}
			return mapSlice(rows, func(km models.KnotMember) string { return km.Subject.String() }), nil
		},
	)
}

func (r *roster) GetRepoCollaborators(ctx context.Context, host, repoDid string) ([]string, error) {
	return r.serve(ctx, collabScope(repoDid),
		func() error {
			repo, perr := syntax.ParseDID(repoDid)
			if perr != nil {
				return perr
			}
			return r.reconcile(collabScope(repoDid),
				func() ([]string, error) { return r.src.GetRepoCollaborators(ctx, host, repoDid) },
				func(tx *sql.Tx) error { return db.DeleteCollaborator(tx, orm.FilterEq("repo_did", repoDid)) },
				func(tx *sql.Tx, did syntax.DID) error {
					return db.AddCollaborator(tx, models.Collaborator{SubjectDid: did, RepoDid: repo})
				},
				func(subject string, perr error) {
					r.log.Warn("dropping malformed collaborator DID from reconcile", "repo_did", repoDid, "subject", subject, "error", perr)
				},
			)
		},
		func() ([]string, error) {
			rows, err := db.GetCollaborators(r.store, orm.FilterEq("repo_did", repoDid))
			if err != nil {
				return nil, err
			}
			return mapSlice(rows, func(c models.Collaborator) string { return c.SubjectDid.String() }), nil
		},
	)
}

func (r *roster) InvalidateMembers(host string) {
	_ = clearSyncedAt(r.store, memberScope(host))
}

func (r *roster) InvalidateCollaborators(host, repoDid string) {
	_ = clearSyncedAt(r.store, collabScope(repoDid))
}

func (r *roster) serve(ctx context.Context, key string, reconcile func() error, read func() ([]string, error)) ([]string, error) {
	if memo := memoFrom(ctx); memo != nil {
		if v, ok := memo.get(key); ok {
			return slices.Clone(v), nil
		}
	}

	recErr := r.maybeReconcile(key, reconcile)

	subjects, err := read()
	if err != nil {
		return nil, err
	}

	if len(subjects) == 0 && recErr != nil && !r.everSynced(key) {
		return nil, fmt.Errorf("%w: %v", ErrKnotUnreachable, recErr)
	}

	subjects = dedup(subjects)
	if memo := memoFrom(ctx); memo != nil {
		memo.put(key, subjects)
	}
	return slices.Clone(subjects), nil
}

func (r *roster) maybeReconcile(key string, reconcile func() error) error {
	if r.fresh(key) {
		return nil
	}
	if r.backingOff(key) {
		return errReconcileBackoff
	}
	_, err, _ := r.group.Do(key, func() (any, error) {
		if r.fresh(key) {
			return nil, nil
		}
		if r.backingOff(key) {
			return nil, errReconcileBackoff
		}
		return nil, reconcile()
	})
	return err
}

func (r *roster) reconcile(
	scope string,
	fetch func() ([]string, error),
	drop func(*sql.Tx) error,
	add func(*sql.Tx, syntax.DID) error,
	warn func(subject string, perr error),
) error {
	st := r.acquire(scope)
	defer r.release(scope, st)

	subjects, err := fetch()
	if err != nil {
		r.markFailed(st)
		return err
	}
	return r.commitReconcile(st, scope, func(tx *sql.Tx) error {
		if err := drop(tx); err != nil {
			return err
		}
		for _, s := range subjects {
			did, perr := syntax.ParseDID(s)
			if perr != nil {
				warn(s, perr)
				continue
			}
			if err := add(tx, did); err != nil {
				return err
			}
		}
		return nil
	})
}

func (r *roster) commitReconcile(st *scopeState, scope string, replace func(*sql.Tx) error) error {
	st.mu.Lock()
	defer st.mu.Unlock()

	tx, err := r.store.Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if err := replace(tx); err != nil {
		return err
	}
	if err := setSyncedAt(tx, scope, r.now()); err != nil {
		return err
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	r.clearFailed(st)
	return nil
}

func (r *roster) acquire(scope string) *scopeState {
	r.mu.Lock()
	defer r.mu.Unlock()
	st := r.scopes[scope]
	if st == nil {
		st = &scopeState{}
		r.scopes[scope] = st
	}
	st.refs++
	return st
}

func (r *roster) release(scope string, st *scopeState) {
	r.mu.Lock()
	defer r.mu.Unlock()
	st.refs--
	if st.refs == 0 && st.failedAt.IsZero() {
		delete(r.scopes, scope)
	}
}

func (r *roster) markFailed(st *scopeState) {
	r.mu.Lock()
	defer r.mu.Unlock()
	st.failedAt = r.now()
}

func (r *roster) clearFailed(st *scopeState) {
	r.mu.Lock()
	defer r.mu.Unlock()
	st.failedAt = time.Time{}
}

func (r *roster) backingOff(scope string) bool {
	r.mu.Lock()
	defer r.mu.Unlock()
	st, ok := r.scopes[scope]
	if !ok {
		return false
	}
	return !st.failedAt.IsZero() && r.now().Sub(st.failedAt) < reconcileBackoff
}

func (r *roster) fresh(key string) bool {
	at, ok, err := getSyncedAt(r.store, key)
	if err != nil || !ok {
		return false
	}
	return r.now().Sub(at) < r.ttl
}

func (r *roster) everSynced(key string) bool {
	_, ok, _ := getSyncedAt(r.store, key)
	return ok
}

func memberScope(host string) string { return "m\x00" + host }

func collabScope(repoDid string) string { return "c\x00" + repoDid }

func getSyncedAt(e db.Execer, key string) (time.Time, bool, error) {
	var raw string
	err := e.QueryRow(`select synced_at from knotacl_sync where scope_key = ?`, key).Scan(&raw)
	if errors.Is(err, sql.ErrNoRows) {
		return time.Time{}, false, nil
	}
	if err != nil {
		return time.Time{}, false, err
	}
	at, err := time.Parse(time.RFC3339, raw)
	if err != nil {
		return time.Time{}, false, err
	}
	return at, true, nil
}

func setSyncedAt(e db.Execer, key string, at time.Time) error {
	_, err := e.Exec(
		`insert into knotacl_sync (scope_key, synced_at) values (?, ?)
		 on conflict(scope_key) do update set synced_at = excluded.synced_at`,
		key, at.UTC().Format(time.RFC3339),
	)
	return err
}

func clearSyncedAt(e db.Execer, key string) error {
	_, err := e.Exec(`delete from knotacl_sync where scope_key = ?`, key)
	return err
}
