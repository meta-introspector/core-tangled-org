package db

import (
	"context"
	"database/sql"
	"errors"
	"time"

	"tangled.org/core/spindle/quota"
)

var _ quota.MinutesStore = (*QuotaStore)(nil)

// 90 days just has to outlast a duplicate finish, not a billing period
const minutesLedgerRetention = 90 * 24 * time.Hour

// a year of history plus the month being read back
const minutesUsageRetentionMonths = 13

func (d *QuotaStore) CheckMinutes(ctx context.Context, id quota.Identity) error {
	conn, err := d.db.Conn(ctx)
	if err != nil {
		return err
	}
	defer conn.Close()

	for _, period := range quota.CIMinutesPeriods {
		start, end := period.Window(d.now())
		for _, subject := range minutesSubjects(id) {
			limit, err := d.limitFor(ctx, conn, subject.scope, subject.did, period.Resource)
			if err != nil {
				return err
			}
			if limit == nil {
				continue
			}
			used, err := minutesUsed(ctx, conn, subject.did, period.Resource, start)
			if err != nil {
				return err
			}
			if used >= *limit {
				return &quota.MinutesDenial{Scope: subject.scope, Period: period, Used: used, Limit: *limit, ResetsAt: end}
			}
		}
	}
	return nil
}

func minutesUsed(ctx context.Context, conn *sql.Conn, did, resource string, start time.Time) (int64, error) {
	var used int64
	err := conn.QueryRowContext(ctx, `
		SELECT used FROM quota_usage_periods
		WHERE did = ? AND resource = ? AND period_start = ?
	`, did, resource, start.Unix()).Scan(&used)
	if errors.Is(err, sql.ErrNoRows) {
		return 0, nil
	}
	return used, err
}

func (d *QuotaStore) RecordMinutes(ctx context.Context, usageID string, id quota.Identity, minutes int64) error {
	if minutes <= 0 {
		return nil
	}
	return d.withTx(ctx, func(conn *sql.Conn) error {
		now := d.now()
		res, err := conn.ExecContext(ctx, `
			INSERT OR IGNORE INTO quota_usage_ledger (usage_id, recorded_at) VALUES (?, ?)
		`, usageID, now.Unix())
		if err != nil {
			return err
		}
		if n, err := res.RowsAffected(); err != nil || n == 0 {
			return err
		}
		if _, err := conn.ExecContext(ctx, `
			DELETE FROM quota_usage_ledger WHERE recorded_at < ?
		`, now.Add(-minutesLedgerRetention).Unix()); err != nil {
			return err
		}
		if _, err := conn.ExecContext(ctx, `
			DELETE FROM quota_usage_periods WHERE period_start < ?
		`, now.AddDate(0, -minutesUsageRetentionMonths, 0).Unix()); err != nil {
			return err
		}

		for _, period := range quota.CIMinutesPeriods {
			start, _ := period.Window(now)
			for _, subject := range minutesSubjects(id) {
				used, err := minutesUsed(ctx, conn, subject.did, period.Resource, start)
				if err != nil {
					return err
				}
				used, err = addQuotaUsage(used, minutes)
				if err != nil {
					return err
				}
				if _, err := conn.ExecContext(ctx, `
					INSERT INTO quota_usage_periods (did, resource, period_start, scope, used)
					VALUES (?, ?, ?, ?, ?)
					ON CONFLICT(did, resource, period_start) DO UPDATE SET used = excluded.used
				`, subject.did, period.Resource, start.Unix(), string(subject.scope), used); err != nil {
					return err
				}
			}
		}
		return nil
	})
}

type minutesSubject struct {
	scope quota.Scope
	did   string
}

// if the repo owns itself, don't charge it twice
func minutesSubjects(id quota.Identity) []minutesSubject {
	subjects := []minutesSubject{{quota.ScopeRepo, id.RepoDID}}
	if id.OwnerDID != id.RepoDID {
		subjects = append(subjects, minutesSubject{quota.ScopeUser, id.OwnerDID})
	}
	return subjects
}

func (d *QuotaStore) listMinutesUsage(ctx context.Context, tx *sql.Tx) ([]quota.Usage, error) {
	var usages []quota.Usage
	for _, period := range quota.CIMinutesPeriods {
		start, _ := period.Window(d.now())
		rows, err := tx.QueryContext(ctx, `
			SELECT scope, did, used FROM quota_usage_periods
			WHERE resource = ? AND period_start = ? AND used > 0
			ORDER BY scope, did
		`, period.Resource, start.Unix())
		if err != nil {
			return nil, err
		}
		for rows.Next() {
			u := quota.Usage{Resource: period.Resource}
			if err := rows.Scan(&u.Scope, &u.DID, &u.Used); err != nil {
				rows.Close()
				return nil, err
			}
			usages = append(usages, u)
		}
		if err := errors.Join(rows.Err(), rows.Close()); err != nil {
			return nil, err
		}
	}
	return usages, nil
}
