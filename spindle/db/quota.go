package db

import (
	"context"
	"crypto/rand"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"math"
	"slices"
	"time"

	"tangled.org/core/spindle/quota"
)

type QuotaStore struct {
	db       *DB
	defaults quota.Defaults
	now      func() time.Time
}

var _ quota.Store = (*QuotaStore)(nil)

func NewQuotaStore(db *DB, defaults quota.Defaults) *QuotaStore {
	return &QuotaStore{
		db:       db,
		defaults: defaults,
		now:      time.Now,
	}
}

func addQuotaUsage(total, amount int64) (int64, error) {
	if amount < 0 || amount > math.MaxInt64-total {
		return 0, fmt.Errorf("quota usage overflow: %d + %d", total, amount)
	}
	return total + amount, nil
}

func sumQuotaUsage(ctx context.Context, conn execQuerier, kind, key string, amount int64, query string, args ...any) (total int64, exists bool, err error) {
	rows, err := conn.QueryContext(ctx, query, args...)
	if err != nil {
		return 0, false, err
	}
	defer rows.Close()

	for rows.Next() {
		var rowKind, rowKey string
		var rowAmount int64
		if err := rows.Scan(&rowKind, &rowKey, &rowAmount); err != nil {
			return 0, false, err
		}
		total, err = addQuotaUsage(total, rowAmount)
		if err != nil {
			return 0, false, err
		}
		exists = exists || rowKind == kind && rowKey == key && rowAmount == amount
	}
	return total, exists, rows.Err()
}

func (d *QuotaStore) Close() error {
	return d.db.Close()
}

func (d *QuotaStore) withTx(ctx context.Context, fn func(conn *sql.Conn) error) (retErr error) {
	conn, err := d.db.Conn(ctx)
	if err != nil {
		return err
	}
	defer conn.Close()

	_, err = conn.ExecContext(ctx, "BEGIN IMMEDIATE")
	if err != nil {
		return err
	}
	var committed bool
	defer func() {
		if !committed {
			rollbackCtx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
			defer cancel()
			if _, rollbackErr := conn.ExecContext(rollbackCtx, "ROLLBACK"); rollbackErr != nil {
				retErr = errors.Join(retErr, fmt.Errorf("rollback quota transaction: %w", rollbackErr))
			}
		}
	}()

	if err := fn(conn); err != nil {
		return err
	}

	_, err = conn.ExecContext(ctx, "COMMIT")
	if err != nil {
		return err
	}
	committed = true
	return nil
}

func (d *QuotaStore) withReadTx(ctx context.Context, fn func(tx *sql.Tx) error) error {
	tx, err := d.db.BeginTx(ctx, &sql.TxOptions{ReadOnly: true})
	if err != nil {
		return err
	}
	defer tx.Rollback()

	if err := fn(tx); err != nil {
		return err
	}

	return tx.Commit()
}

func (d *QuotaStore) Reserve(ctx context.Context, req quota.ReserveRequest) (quota.Reservation, error) {
	if err := quota.Validate(req); err != nil {
		return quota.Reservation{}, err
	}

	var res quota.Reservation
	err := d.withTx(ctx, func(conn *sql.Conn) (err error) {
		res, err = d.reserveOn(ctx, conn, req, false)
		return err
	})
	if err != nil {
		return quota.Reservation{}, err
	}
	return res, nil
}

// same check as Reserve minus the write lock, which keeps pollers off it
func (d *QuotaStore) CheckDenied(ctx context.Context, req quota.ReserveRequest) (quota.Reservation, bool, error) {
	if err := quota.Validate(req); err != nil {
		return quota.Reservation{}, false, err
	}
	conn, err := d.db.Conn(ctx)
	if err != nil {
		return quota.Reservation{}, false, err
	}
	defer conn.Close()

	res, err := d.reserveOn(ctx, conn, req, true)
	if err != nil {
		return quota.Reservation{}, false, err
	}
	return res, !res.Allowed && res.Reason != "", nil
}

func (d *QuotaStore) reserveOn(ctx context.Context, conn execQuerier, req quota.ReserveRequest, dryRun bool) (quota.Reservation, error) {
	if !dryRun {
		_, err := conn.ExecContext(ctx, `
			INSERT INTO quota_repo_owners (repo_did, owner_did)
			VALUES (?, ?)
			ON CONFLICT(repo_did) DO UPDATE SET owner_did = excluded.owner_did
		`, req.Identity.RepoDID, req.Identity.OwnerDID)
		if err != nil {
			return quota.Reservation{}, err
		}
	}

	live, err := queryAmountsByID(ctx, conn, `
		SELECT id, resource, amount FROM quota_reservations
		WHERE repo_did = ? AND kind = ? AND key = ? AND phase IN ('reserved', 'publishing', 'active')
	`, req.Identity.RepoDID, string(req.Kind), req.Key)
	if err != nil {
		return quota.Reservation{}, err
	}
	for id, amounts := range live {
		if sameAmounts(amounts, req.Resources) {
			return quota.Reservation{ID: id, Allowed: true, Reason: quota.ReasonUnlimited}, nil
		}
	}

	allocated, err := queryAmountsByID(ctx, conn, `
		SELECT '', resource, amount FROM quota_allocations
		WHERE repo_did = ? AND kind = ? AND key = ?
	`, req.Identity.RepoDID, string(req.Kind), req.Key)
	if err != nil {
		return quota.Reservation{}, err
	}
	// a nix object reserves again even when already charged
	if req.NixObject == nil && sameAmounts(allocated[""], req.Resources) {
		return quota.Reservation{Allowed: true, Reason: quota.ReasonUnlimited}, nil
	}

	deny := func(reason, resource string) quota.Reservation {
		return quota.Reservation{Temporary: true, Reason: reason, Resource: resource}
	}
	refuse := func(scope quota.Scope, reason, resource string, requested, limit int64) quota.Reservation {
		return quota.Reservation{Reason: reason, Resource: resource, Scope: scope, Requested: requested, Limit: limit}
	}

	sortedResources := slices.Sorted(maps.Keys(req.Resources))
	soft := req.Soft()

	// this runs before the limits on running workflows, because a workflow that can never fit should fail right away instead of waiting in the queue
	for _, limitName := range slices.Sorted(maps.Keys(quota.WorkflowLimits)) {
		amount, ok := req.Resources[quota.WorkflowLimits[limitName]]
		if !ok {
			continue
		}
		for _, subject := range []struct {
			scope  quota.Scope
			did    string
			reason string
		}{
			{quota.ScopeRepo, req.Identity.RepoDID, quota.ReasonRepoLimit},
			{quota.ScopeUser, req.Identity.OwnerDID, quota.ReasonUserLimit},
		} {
			limit, err := d.limitFor(ctx, conn, subject.scope, subject.did, limitName)
			if err != nil {
				return quota.Reservation{}, err
			}
			if limit != nil && amount > *limit {
				return refuse(subject.scope, subject.reason, limitName, amount, *limit), nil
			}
		}
	}

	for _, resource := range sortedResources {
		amount := req.Resources[resource]

		repoLimit, err := d.limitFor(ctx, conn, quota.ScopeRepo, req.Identity.RepoDID, resource)
		if err != nil {
			return quota.Reservation{}, err
		}
		currentRepoUsage, existsRepo, err := sumQuotaUsage(ctx, conn, string(req.Kind), req.Key, amount, `
			SELECT kind, key, amount FROM (
				SELECT kind, key, amount FROM quota_allocations WHERE repo_did = ? AND resource = ?
				UNION
				SELECT kind, key, amount FROM quota_reservations WHERE repo_did = ? AND resource = ? AND phase IN ('reserved', 'publishing', 'active')
			)
		`, req.Identity.RepoDID, resource, req.Identity.RepoDID, resource)
		if err != nil {
			return quota.Reservation{}, err
		}
		if amount > math.MaxInt64-currentRepoUsage {
			return deny(quota.ReasonRepoLimit, resource), nil
		}
		if repoLimit != nil && *repoLimit >= 0 {
			if amount > *repoLimit {
				return refuse(quota.ScopeRepo, quota.ReasonRepoLimit, resource, amount, *repoLimit), nil
			}
			repoBound, repoAdditional := *repoLimit, amount
			if soft {
				repoBound = quota.SoftCeiling(*repoLimit)
				if existsRepo {
					repoAdditional = 0
				}
			}
			if !(soft && repoAdditional == 0) && repoAdditional > repoBound-currentRepoUsage {
				return deny(quota.ReasonRepoLimit, resource), nil
			}
		}

		userLimit, err := d.limitFor(ctx, conn, quota.ScopeUser, req.Identity.OwnerDID, resource)
		if err != nil {
			return quota.Reservation{}, err
		}
		currentUserUsage, existsOwner, err := sumQuotaUsage(ctx, conn, string(req.Kind), req.Key, amount, `
			SELECT kind, key, amount FROM (
				SELECT a.kind, a.key, a.amount
				FROM quota_allocations a
				JOIN quota_repo_owners r ON a.repo_did = r.repo_did
				WHERE r.owner_did = ? AND a.resource = ?
				UNION
				SELECT res.kind, res.key, res.amount
				FROM quota_reservations res
				WHERE res.owner_did = ? AND res.resource = ? AND res.phase IN ('reserved', 'publishing', 'active')
			)
		`, req.Identity.OwnerDID, resource, req.Identity.OwnerDID, resource)
		if err != nil {
			return quota.Reservation{}, err
		}

		var additional int64
		if !existsOwner {
			additional = amount
		}
		if additional > math.MaxInt64-currentUserUsage {
			return deny(quota.ReasonUserLimit, resource), nil
		}
		if userLimit != nil && *userLimit >= 0 {
			if additional > *userLimit {
				return refuse(quota.ScopeUser, quota.ReasonUserLimit, resource, additional, *userLimit), nil
			}
			userBound := *userLimit
			if soft {
				userBound = quota.SoftCeiling(userBound)
			}
			if additional > 0 && additional > userBound-currentUserUsage {
				return deny(quota.ReasonUserLimit, resource), nil
			}
		}
	}

	if dryRun {
		return quota.Reservation{Allowed: true}, nil
	}

	resID := req.ID
	if resID == "" {
		var b [16]byte
		if _, err := rand.Read(b[:]); err != nil {
			return quota.Reservation{}, err
		}
		resID = hex.EncodeToString(b[:])
	}

	phase := "reserved"
	if req.Kind == quota.KindWorkflow {
		phase = "active"
	}

	var nixObject any
	if req.NixObject != nil {
		encoded, err := json.Marshal(req.NixObject)
		if err != nil {
			return quota.Reservation{}, err
		}
		nixObject = string(encoded)
	}

	for _, resource := range sortedResources {
		_, err = conn.ExecContext(ctx, `
			INSERT INTO quota_reservations (id, resource, kind, key, amount, repo_did, owner_did, phase, created_at, nix_object)
			VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
		`, resID, resource, string(req.Kind), req.Key, req.Resources[resource], req.Identity.RepoDID, req.Identity.OwnerDID, phase, time.Now().Unix(), nixObject)
		if err != nil {
			return quota.Reservation{}, err
		}
	}

	reason := quota.ReasonUnlimited
	for _, resource := range sortedResources {
		repoLimit, err := d.limitFor(ctx, conn, quota.ScopeRepo, req.Identity.RepoDID, resource)
		if err != nil {
			return quota.Reservation{}, err
		}
		userLimit, err := d.limitFor(ctx, conn, quota.ScopeUser, req.Identity.OwnerDID, resource)
		if err != nil {
			return quota.Reservation{}, err
		}
		if repoLimit != nil || userLimit != nil {
			reason = quota.ReasonWithinLimit
			break
		}
	}
	return quota.Reservation{ID: resID, Allowed: true, Reason: reason}, nil
}

// LimitFor is nil when the resource is unlimited
func (d *QuotaStore) LimitFor(ctx context.Context, scope quota.Scope, did, resource string) (*int64, error) {
	conn, err := d.db.Conn(ctx)
	if err != nil {
		return nil, err
	}
	defer conn.Close()
	return d.limitFor(ctx, conn, scope, did, resource)
}

// a null override means unlimited, not the default
func (d *QuotaStore) limitFor(ctx context.Context, conn execQuerier, scope quota.Scope, did, resource string) (*int64, error) {
	var override sql.NullInt64
	err := conn.QueryRowContext(ctx, `
		SELECT max_amount FROM quota_limits
		WHERE did = ? AND resource = ?
	`, did, resource).Scan(&override)
	switch {
	case err == nil:
		if !override.Valid {
			return nil, nil
		}
		return &override.Int64, nil
	case !errors.Is(err, sql.ErrNoRows):
		return nil, err
	}
	if val := d.defaults[scope][resource]; val > 0 {
		return &val, nil
	}
	return nil, nil
}

func queryAmountsByID(ctx context.Context, conn execQuerier, query string, args ...any) (map[string]map[string]int64, error) {
	rows, err := conn.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()

	out := make(map[string]map[string]int64)
	for rows.Next() {
		var id, resource string
		var amount int64
		if err := rows.Scan(&id, &resource, &amount); err != nil {
			return nil, err
		}
		if out[id] == nil {
			out[id] = make(map[string]int64)
		}
		out[id][resource] = amount
	}
	return out, rows.Err()
}

func sameAmounts(have, want map[string]int64) bool {
	if len(have) != len(want) {
		return false
	}
	for r, amt := range want {
		if have[r] != amt {
			return false
		}
	}
	return true
}

func (d *QuotaStore) BeginCommit(ctx context.Context, reservationID string) error {
	if reservationID == "" {
		return nil
	}
	return d.withTx(ctx, func(conn *sql.Conn) error {
		var phase string
		err := conn.QueryRowContext(ctx, `
			SELECT phase FROM quota_reservations WHERE id = ? LIMIT 1
		`, reservationID).Scan(&phase)
		if errors.Is(err, sql.ErrNoRows) {
			return nil
		} else if err != nil {
			return err
		}

		if phase == "reserved" {
			_, err = conn.ExecContext(ctx, `
				UPDATE quota_reservations SET phase = 'publishing' WHERE id = ?
			`, reservationID)
			return err
		}
		return nil
	})
}

func (d *QuotaStore) Commit(ctx context.Context, reservationID string) error {
	if reservationID == "" {
		return nil
	}
	return d.withTx(ctx, func(conn *sql.Conn) error {
		return d.commitOn(ctx, conn, reservationID)
	})
}

// ChargeTx reserves and commits inside the caller's transaction
func (d *QuotaStore) ChargeTx(ctx context.Context, tx execQuerier, req quota.ReserveRequest) (quota.Reservation, error) {
	if err := quota.Validate(req); err != nil {
		return quota.Reservation{}, err
	}
	res, err := d.reserveOn(ctx, tx, req, false)
	if err != nil || !res.Allowed || res.ID == "" {
		return res, err
	}
	return res, d.commitOn(ctx, tx, res.ID)
}

func (d *QuotaStore) commitOn(ctx context.Context, conn execQuerier, reservationID string) error {
	rows, err := conn.QueryContext(ctx, `
		SELECT resource, kind, key, amount, repo_did, owner_did, nix_object FROM quota_reservations WHERE id = ?
	`, reservationID)
	if err != nil {
		return err
	}
	defer rows.Close()

	type resItem struct {
		resource string
		kind     string
		key      string
		amount   int64
		repo     string
		owner    string
	}
	var items []resItem
	var nixObject sql.NullString
	for rows.Next() {
		var item resItem
		if err := rows.Scan(&item.resource, &item.kind, &item.key, &item.amount, &item.repo, &item.owner, &nixObject); err != nil {
			return err
		}
		items = append(items, item)
	}

	if len(items) == 0 {
		return nil
	}

	for _, item := range items {
		_, err = conn.ExecContext(ctx, `
			INSERT INTO quota_allocations (repo_did, resource, kind, key, amount)
			VALUES (?, ?, ?, ?, ?)
			ON CONFLICT(repo_did, resource, kind, key)
			DO UPDATE SET amount = excluded.amount
		`, item.repo, item.resource, item.kind, item.key, item.amount)
		if err != nil {
			return err
		}
	}

	if nixObject.Valid {
		if err := d.upsertNixObject(ctx, conn, items[0].repo, items[0].owner, nixObject.String); err != nil {
			return err
		}
	}

	_, err = conn.ExecContext(ctx, `
		DELETE FROM quota_reservations WHERE id = ?
	`, reservationID)
	return err
}

func (d *QuotaStore) Release(ctx context.Context, reservationID string) error {
	if reservationID == "" {
		return nil
	}
	return d.withTx(ctx, func(conn *sql.Conn) error {
		_, err := conn.ExecContext(ctx, `
			DELETE FROM quota_reservations WHERE id = ?
		`, reservationID)
		return err
	})
}

func (d *QuotaStore) SetLimit(ctx context.Context, did string, resource string, limit int64) error {
	if err := quota.ValidateOverride(did, resource); err != nil {
		return err
	}
	return d.withTx(ctx, func(conn *sql.Conn) error {
		var val any
		if limit <= 0 {
			val = nil
		} else {
			val = limit
		}
		_, err := conn.ExecContext(ctx, `
			INSERT OR REPLACE INTO quota_limits (did, resource, max_amount)
			VALUES (?, ?, ?)
		`, did, resource, val)
		return err
	})
}

func (d *QuotaStore) UnsetLimit(ctx context.Context, did string, resource string) error {
	if err := quota.ValidateOverride(did, resource); err != nil {
		return err
	}
	return d.withTx(ctx, func(conn *sql.Conn) error {
		_, err := conn.ExecContext(ctx, `
			DELETE FROM quota_limits WHERE did = ? AND resource = ?
		`, did, resource)
		return err
	})
}

func (d *QuotaStore) GetLimit(ctx context.Context, did string, resource string) (*quota.Limit, error) {
	if err := quota.ValidateOverride(did, resource); err != nil {
		return nil, err
	}
	var limit *quota.Limit
	err := d.withReadTx(ctx, func(tx *sql.Tx) error {
		var maxAmt *int64
		err := tx.QueryRowContext(ctx, `
			SELECT max_amount FROM quota_limits WHERE did = ? AND resource = ?
		`, did, resource).Scan(&maxAmt)
		if errors.Is(err, sql.ErrNoRows) {
			return nil
		}
		if err != nil {
			return err
		}
		l := quota.Limit{DID: did, Resource: resource, Limit: -1}
		if maxAmt != nil {
			l.Limit = *maxAmt
		}
		limit = &l
		return nil
	})
	if err != nil {
		return nil, err
	}
	return limit, nil
}

func (d *QuotaStore) ListLimits(ctx context.Context) ([]quota.Limit, error) {
	var limits []quota.Limit
	err := d.withReadTx(ctx, func(tx *sql.Tx) error {
		rows, err := tx.QueryContext(ctx, `
			SELECT did, resource, max_amount FROM quota_limits ORDER BY did, resource
		`)
		if err != nil {
			return err
		}
		defer rows.Close()

		for rows.Next() {
			var l quota.Limit
			var resStr string
			var maxAmt *int64
			if err := rows.Scan(&l.DID, &resStr, &maxAmt); err != nil {
				return err
			}
			l.Resource = resStr
			if maxAmt != nil {
				l.Limit = *maxAmt
			} else {
				l.Limit = -1
			}
			limits = append(limits, l)
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	return limits, nil
}

func (d *QuotaStore) ListUsage(ctx context.Context) ([]quota.Usage, error) {
	var usages []quota.Usage
	err := d.withReadTx(ctx, func(tx *sql.Tx) error {
		collect := func(scope quota.Scope, query string) error {
			rows, err := tx.QueryContext(ctx, query)
			if err != nil {
				return err
			}
			defer rows.Close()

			for rows.Next() {
				var did, resource string
				var amount int64
				if err := rows.Scan(&did, &resource, &amount); err != nil {
					return err
				}
				if amount == 0 {
					continue
				}
				if len(usages) == 0 || usages[len(usages)-1].Scope != scope ||
					usages[len(usages)-1].DID != did || usages[len(usages)-1].Resource != resource {
					usages = append(usages, quota.Usage{Scope: scope, DID: did, Resource: resource})
				}
				usage := &usages[len(usages)-1]
				usage.Used, err = addQuotaUsage(usage.Used, amount)
				if err != nil {
					return fmt.Errorf("%s %s %s: %w", scope, did, resource, err)
				}
			}
			return rows.Err()
		}

		if err := collect(quota.ScopeRepo, `
			SELECT repo_did, resource, amount
			FROM (
				SELECT repo_did, resource, kind, key, amount
				FROM quota_allocations
				UNION
				SELECT repo_did, resource, kind, key, amount
				FROM quota_reservations
				WHERE phase IN ('reserved', 'publishing', 'active')
				UNION
				SELECT repo_did, '`+quota.ResourceWebhooks+`', 'webhook', cast(id as text), 1
				FROM webhooks
			)
			ORDER BY repo_did, resource
		`); err != nil {
			return err
		}

		if err := collect(quota.ScopeUser, `
			SELECT owner_did, resource, amount
			FROM (
				SELECT owners.owner_did, allocations.resource,
					allocations.kind, allocations.key, allocations.amount
				FROM quota_allocations AS allocations
				JOIN quota_repo_owners AS owners
					ON allocations.repo_did = owners.repo_did
				UNION
				SELECT owner_did, resource, kind, key, amount
				FROM quota_reservations
				WHERE phase IN ('reserved', 'publishing', 'active')
				UNION
				SELECT coalesce(owners.owner_did, repos.owner) as owner_did,
					'`+quota.ResourceWebhooks+`', 'webhook', cast(webhooks.id as text), 1
				FROM webhooks
				JOIN repos ON repos.repo_did = webhooks.repo_did
				LEFT JOIN quota_repo_owners AS owners
					ON owners.repo_did = webhooks.repo_did
			)
			ORDER BY owner_did, resource
		`); err != nil {
			return err
		}

		minutes, err := d.listMinutesUsage(ctx, tx)
		usages = append(usages, minutes...)
		return err
	})
	if err != nil {
		return nil, err
	}
	return usages, nil
}

func (d *QuotaStore) MetricsSnapshot(ctx context.Context) (quota.MetricsSnapshot, error) {
	snapshot := quota.MetricsSnapshot{
		Usage: map[quota.Scope]map[string]float64{
			quota.ScopeUser: make(map[string]float64),
			quota.ScopeRepo: make(map[string]float64),
		},
		Subjects: map[quota.Scope]map[string]map[string]int64{
			quota.ScopeUser: make(map[string]map[string]int64),
			quota.ScopeRepo: make(map[string]map[string]int64),
		},
	}

	resources := make(map[string]struct{})
	for _, defaults := range d.defaults {
		for resource := range defaults {
			resources[resource] = struct{}{}
		}
	}

	scopes := []quota.Scope{quota.ScopeUser, quota.ScopeRepo}
	statuses := []string{"unlimited", "under_limit", "near_limit", "at_limit", "over_limit"}

	for _, sc := range scopes {
		for res := range resources {
			snapshot.Subjects[sc][res] = make(map[string]int64)
			for _, st := range statuses {
				snapshot.Subjects[sc][res][st] = 0
			}
		}
	}

	limits, err := d.ListLimits(ctx)
	if err != nil {
		return snapshot, err
	}
	usages, err := d.ListUsage(ctx)
	if err != nil {
		return snapshot, err
	}

	rows, err := d.db.QueryContext(ctx, `SELECT repo_did, owner_did FROM quota_repo_owners`)
	if err != nil {
		return snapshot, err
	}
	repoDids := map[string]struct{}{}
	subjects := map[quota.Scope]map[string]struct{}{
		quota.ScopeUser: {},
		quota.ScopeRepo: {},
	}
	for rows.Next() {
		var repoDID, ownerDID string
		if err := rows.Scan(&repoDID, &ownerDID); err != nil {
			rows.Close()
			return snapshot, err
		}
		if repoDID != "" {
			repoDids[repoDID] = struct{}{}
			subjects[quota.ScopeRepo][repoDID] = struct{}{}
		}
		if ownerDID != "" {
			subjects[quota.ScopeUser][ownerDID] = struct{}{}
		}
	}
	if err := rows.Close(); err != nil {
		return snapshot, err
	}
	if err := rows.Err(); err != nil {
		return snapshot, err
	}

	type subjectResource struct {
		scope    quota.Scope
		did      string
		resource string
	}
	limitMap := make(map[[2]string]int64)
	for _, l := range limits {
		limitMap[[2]string{l.DID, l.Resource}] = l.Limit
		// unknown dids use the user axis
		scope := quota.ScopeUser
		if _, ok := repoDids[l.DID]; ok {
			scope = quota.ScopeRepo
		}
		subjects[scope][l.DID] = struct{}{}
		for _, sc := range scopes {
			if _, ok := snapshot.Subjects[sc][l.Resource]; !ok {
				snapshot.Subjects[sc][l.Resource] = make(map[string]int64)
				for _, st := range statuses {
					snapshot.Subjects[sc][l.Resource][st] = 0
				}
			}
		}
	}

	usageMap := make(map[subjectResource]int64)
	for _, u := range usages {
		key := subjectResource{scope: u.Scope, did: u.DID, resource: u.Resource}
		usageMap[key] = u.Used
		subjects[u.Scope][u.DID] = struct{}{}
		snapshot.Usage[u.Scope][u.Resource] += float64(u.Used)
		for _, sc := range scopes {
			if _, ok := snapshot.Subjects[sc][u.Resource]; !ok {
				snapshot.Subjects[sc][u.Resource] = make(map[string]int64)
				for _, st := range statuses {
					snapshot.Subjects[sc][u.Resource][st] = 0
				}
			}
		}
	}

	for _, scope := range scopes {
		for did := range subjects[scope] {
			for resource := range snapshot.Subjects[scope] {
				key := subjectResource{scope: scope, did: did, resource: resource}
				used := usageMap[key]
				limit, hasLimit := limitMap[[2]string{did, resource}]
				if !hasLimit && d.defaults != nil {
					if defaults, ok := d.defaults[scope]; ok {
						if value, ok := defaults[resource]; ok && value > 0 {
							limit = value
							hasLimit = true
						}
					}
				}

				status := "unlimited"
				if hasLimit && limit >= 0 {
					status = classifyStatus(used, limit)
				}
				snapshot.Subjects[scope][resource][status]++
			}
		}
	}

	// per-workflow limits are left out because nothing is ever counted against them
	for _, scope := range scopes {
		for limit := range quota.WorkflowLimits {
			delete(snapshot.Subjects[scope], limit)
		}
	}
	return snapshot, nil
}

func classifyStatus(used, limit int64) string {
	if limit < 0 {
		return "unlimited"
	}
	if used > limit {
		return "over_limit"
	}
	if used == limit {
		return "at_limit"
	}
	if used >= limit-limit/5 {
		return "near_limit"
	}
	return "under_limit"
}

// NixPublishing is an attic upload a restart cut off. it may already be in attic
type NixPublishing struct {
	ReservationID string
	Cache         string
	StoreHash     string
	CreatedAt     time.Time
}

// Recover returns the publishing attic uploads because only attic can say if they landed
func (d *QuotaStore) Recover(ctx context.Context, liveIDs []string) (publishing []NixPublishing, err error) {
	err = d.withTx(ctx, func(conn *sql.Conn) error {
		publishing = nil
		rows, err := conn.QueryContext(ctx, `
			SELECT DISTINCT id, nix_object, created_at FROM quota_reservations
			WHERE phase = 'publishing' AND nix_object IS NOT NULL
			ORDER BY created_at, id
		`)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var id, encoded string
			var createdAt int64
			if err := rows.Scan(&id, &encoded, &createdAt); err != nil {
				return err
			}
			var obj quota.NixObject
			if err := json.Unmarshal([]byte(encoded), &obj); err != nil {
				return fmt.Errorf("decoding the attic object of reservation %s: %w", id, err)
			}
			publishing = append(publishing, NixPublishing{ReservationID: id, Cache: obj.Cache, StoreHash: obj.StoreHash, CreatedAt: time.Unix(createdAt, 0)})
		}
		if err := rows.Err(); err != nil {
			return err
		}
		rows.Close()

		_, err = conn.ExecContext(ctx, `
			DELETE FROM quota_reservations
			WHERE phase = 'reserved' OR (phase = 'publishing' AND nix_object IS NULL)
		`)
		if err != nil {
			return err
		}

		if len(liveIDs) == 0 {
			_, err = conn.ExecContext(ctx, `
				DELETE FROM quota_reservations WHERE phase = 'active'
			`)
			return err
		}

		args := make([]any, len(liveIDs))
		for i, id := range liveIDs {
			args[i] = id
		}
		_, err = conn.ExecContext(ctx, `
			DELETE FROM quota_reservations WHERE phase = 'active' AND id NOT IN (`+placeholders(len(liveIDs))+`)
		`, args...)
		return err
	})
	return publishing, err
}

// keep the path to match on later, since gc reports store paths, not nar files
func (d *QuotaStore) RecordNixStorePath(ctx context.Context, repoDID, key, storePath string) error {
	_, err := d.db.ExecContext(ctx, `
		UPDATE quota_allocations SET store_path = ?
		WHERE repo_did = ? AND kind = ? AND resource = ? AND key = ?
	`, storePath, repoDID, quota.KindNixCache, quota.ResourceCacheStorageBytes, key)
	return err
}

// one nar can be charged to several repos, and each one gets it back
func (d *QuotaStore) ReleaseNixObjects(ctx context.Context, inputs []string) (released, bytes int64, unmatched []string, err error) {
	err = d.withTx(ctx, func(conn *sql.Conn) error {
		released, bytes, unmatched = 0, 0, nil
		for _, input := range inputs {
			var count, amount int64
			if err := conn.QueryRowContext(ctx, `
				SELECT COUNT(*), COALESCE(SUM(amount), 0) FROM quota_allocations
				WHERE kind = ? AND resource = ? AND (key = ? OR store_path = ?)
			`, quota.KindNixCache, quota.ResourceCacheStorageBytes, input, input).Scan(&count, &amount); err != nil {
				return err
			}
			if count == 0 {
				unmatched = append(unmatched, input)
				continue
			}
			if _, err := conn.ExecContext(ctx, `
				DELETE FROM quota_allocations WHERE kind = ? AND resource = ? AND (key = ? OR store_path = ?)
			`, quota.KindNixCache, quota.ResourceCacheStorageBytes, input, input); err != nil {
				return err
			}
			released += count
			bytes += amount
		}
		return nil
	})
	return released, bytes, unmatched, err
}

// DropUnindexedNixCharges drops nix cache charges no attic path backs. only an upload url spindle makes those
func (d *QuotaStore) DropUnindexedNixCharges(ctx context.Context) (dropped, bytes int64, err error) {
	err = d.withTx(ctx, func(conn *sql.Conn) error {
		rows, err := conn.QueryContext(ctx, `
			DELETE FROM quota_allocations
			WHERE kind = ? AND key NOT IN (SELECT cache || '/' || store_hash FROM nix_objects)
			RETURNING amount
		`, quota.KindNixCache)
		if err != nil {
			return err
		}
		defer rows.Close()
		dropped, bytes = 0, 0
		for rows.Next() {
			var amount int64
			if err := rows.Scan(&amount); err != nil {
				return err
			}
			dropped++
			bytes += amount
		}
		return rows.Err()
	})
	return dropped, bytes, err
}

// DeleteQuotaStateForRepo drops every quota row keyed by repo DID (cache
// state lives in quota tables since quota-schema); the repo's limit
// overrides go too, other dids' rows stay.
func (d *DB) DeleteQuotaStateForRepo(ctx context.Context, repoDid string) error {
	tx, err := d.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()

	stmts := []struct {
		query string
		args  []any
	}{
		{`delete from nix_refs where (cache, from_hash) in (select cache, store_hash from nix_objects where repo_did = ?)`, []any{repoDid}},
		{`delete from nix_objects where repo_did = ?`, []any{repoDid}},
		{`delete from quota_reservations where repo_did = ?`, []any{repoDid}},
		{`delete from quota_allocations where repo_did = ?`, []any{repoDid}},
		{`delete from quota_limits where did = ?`, []any{repoDid}},
		{`delete from quota_usage_periods where did = ?`, []any{repoDid}},
		{`delete from quota_repo_owners where repo_did = ?`, []any{repoDid}},
	}
	for _, s := range stmts {
		if _, err := tx.ExecContext(ctx, s.query, s.args...); err != nil {
			return err
		}
	}
	return tx.Commit()
}
