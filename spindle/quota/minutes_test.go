package quota_test

import (
	"context"
	"errors"
	"testing"
	"time"

	"tangled.org/core/spindle/quota"
)

func TestBillableMinutesRoundsUp(t *testing.T) {
	start := time.Date(2026, time.October, 1, 12, 0, 0, 0, time.UTC)
	for _, tc := range []struct {
		ran  time.Duration
		want int64
	}{
		{0, 1},
		{-time.Second, 1},
		{time.Second, 1},
		{time.Minute, 1},
		{61 * time.Second, 2},
		{2 * time.Minute, 2},
		{90*time.Minute + time.Nanosecond, 91},
	} {
		if got := quota.BillableMinutes(start, start.Add(tc.ran)); got != tc.want {
			t.Errorf("BillableMinutes(%s) = %d, want %d", tc.ran, got, tc.want)
		}
	}
}

func TestMonthlyWindowIsTheUTCCalendarMonth(t *testing.T) {
	zone := time.FixedZone("far-east", 14*3600)
	for _, tc := range []struct {
		at         time.Time
		start, end time.Time
	}{
		{
			time.Date(2026, time.October, 17, 5, 0, 0, 0, time.UTC),
			time.Date(2026, time.October, 1, 0, 0, 0, 0, time.UTC),
			time.Date(2026, time.November, 1, 0, 0, 0, 0, time.UTC),
		},
		{
			time.Date(2026, time.December, 31, 23, 59, 59, 0, time.UTC),
			time.Date(2026, time.December, 1, 0, 0, 0, 0, time.UTC),
			time.Date(2027, time.January, 1, 0, 0, 0, 0, time.UTC),
		},
		{
			// 2026-11-01 02:00 in utc+14 is still october 31 in utc
			time.Date(2026, time.November, 1, 2, 0, 0, 0, zone),
			time.Date(2026, time.October, 1, 0, 0, 0, 0, time.UTC),
			time.Date(2026, time.November, 1, 0, 0, 0, 0, time.UTC),
		},
	} {
		start, end := quota.PeriodMonthly.Window(tc.at)
		if !start.Equal(tc.start) || !end.Equal(tc.end) {
			t.Errorf("Window(%s) = [%s, %s), want [%s, %s)", tc.at, start, end, tc.start, tc.end)
		}
	}
}

func TestManagerWithoutMinutesStoreAdmitsAndDropsRecords(t *testing.T) {
	mgr := quota.NewManager(&plainStore{}, 0, nil)
	defer mgr.Close()

	id := quota.Identity{OwnerDID: "did:web:alice", RepoDID: "did:web:alice/repo"}
	if err := mgr.CheckMinutes(context.Background(), id); err != nil {
		t.Fatalf("CheckMinutes = %v, want nil", err)
	}
	if err := mgr.RecordMinutes(context.Background(), "wf", id, 3); err != nil {
		t.Fatalf("RecordMinutes = %v, want nil", err)
	}
}

type plainStore struct{}

func (plainStore) Reserve(context.Context, quota.ReserveRequest) (quota.Reservation, error) {
	return quota.Reservation{Allowed: true}, nil
}
func (plainStore) BeginCommit(context.Context, string) error { return nil }
func (plainStore) Commit(context.Context, string) error      { return nil }
func (plainStore) Release(context.Context, string) error     { return nil }

type minutesObserver struct {
	decisions []string
}

func (o *minutesObserver) RecordDecision(kind, resource string, allowed, temporary bool, reason string) {
	o.decisions = append(o.decisions, kind+"/"+resource+"/"+reason)
}
func (o *minutesObserver) SetWaitDepth(string, int64)               {}
func (o *minutesObserver) RecordWait(string, string, time.Duration) {}

type denyingMinutesStore struct {
	plainStore
	err error
}

func (s denyingMinutesStore) CheckMinutes(context.Context, quota.Identity) error { return s.err }
func (s denyingMinutesStore) RecordMinutes(context.Context, string, quota.Identity, int64) error {
	return nil
}

func TestManagerRecordsMinutesDenialsAsDecisions(t *testing.T) {
	obs := &minutesObserver{}
	denial := &quota.MinutesDenial{Scope: quota.ScopeRepo, Period: quota.PeriodMonthly, Used: 5, Limit: 5}
	mgr := quota.NewManager(denyingMinutesStore{err: denial}, 0, obs)
	defer mgr.Close()

	err := mgr.CheckMinutes(context.Background(), quota.Identity{OwnerDID: "did:web:a", RepoDID: "did:web:a/r"})
	if !errors.Is(err, quota.ErrDenied) {
		t.Fatalf("CheckMinutes = %v, want a denial", err)
	}
	if len(obs.decisions) != 1 || obs.decisions[0] != "workflow/ci_minutes_monthly/repo_limit" {
		t.Fatalf("decisions = %v", obs.decisions)
	}
}
