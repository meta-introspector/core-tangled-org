package quota

import (
	"context"
	"errors"
	"fmt"
	"time"
)

type Period struct {
	Name     string
	Resource string
	// end is exclusive, so t == end belongs to the next period
	window func(t time.Time) (start, end time.Time)
}

const ResourceCIMinutesMonthly = "ci_minutes_monthly"

var PeriodMonthly = Period{
	Name:     "monthly",
	Resource: ResourceCIMinutesMonthly,
	window: func(t time.Time) (time.Time, time.Time) {
		t = t.UTC()
		start := time.Date(t.Year(), t.Month(), 1, 0, 0, 0, 0, time.UTC)
		return start, start.AddDate(0, 1, 0)
	},
}

// new periods also need a default in config, not just an entry here
var CIMinutesPeriods = []Period{PeriodMonthly}

func (p Period) Window(t time.Time) (start, end time.Time) {
	return p.window(t)
}

func BillableMinutes(started, ended time.Time) int64 {
	d := ended.Sub(started)
	if d <= 0 {
		return 1
	}
	return int64((d + time.Minute - 1) / time.Minute)
}

// error text goes straight into the workflow status
type MinutesDenial struct {
	Scope    Scope
	Period   Period
	Used     int64
	Limit    int64
	ResetsAt time.Time
}

func (d *MinutesDenial) Error() string {
	who := "owner"
	if d.Scope == ScopeRepo {
		who = "repo"
	}
	return fmt.Sprintf("%s CI minutes used up (%s): %d of %d, resets %s",
		d.Period.Name, who, d.Used, d.Limit, d.ResetsAt.UTC().Format("2006-01-02 15:04 UTC"))
}

func (d *MinutesDenial) Is(target error) bool { return target == ErrDenied }

func (d *MinutesDenial) Reason() string {
	if d.Scope == ScopeRepo {
		return ReasonRepoLimit
	}
	return ReasonUserLimit
}

type MinutesStore interface {
	// returns a *MinutesDenial when the owner or repo is out for this period
	CheckMinutes(ctx context.Context, id Identity) error
	// adds to every period, and the same usageID is only counted once
	RecordMinutes(ctx context.Context, usageID string, id Identity, minutes int64) error
}

func (m *Manager) CheckMinutes(ctx context.Context, id Identity) error {
	store, ok := m.store.(MinutesStore)
	if !ok {
		return nil
	}
	err := store.CheckMinutes(ctx, id)
	var denial *MinutesDenial
	if errors.As(err, &denial) {
		m.recordDecision(string(KindWorkflow), denial.Period.Resource, false, false, denial.Reason())
	}
	return err
}

func (m *Manager) RecordMinutes(ctx context.Context, usageID string, id Identity, minutes int64) error {
	store, ok := m.store.(MinutesStore)
	if !ok {
		return nil
	}
	return store.RecordMinutes(ctx, usageID, id, minutes)
}
