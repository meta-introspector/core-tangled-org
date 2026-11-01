package db

import (
	"context"
	"errors"
	"sync"
	"testing"
	"time"

	"tangled.org/core/spindle/quota"
)

func minutesDefaults(user, repo int64) quota.Defaults {
	return quota.Defaults{
		quota.ScopeUser: quota.Resources{quota.ResourceCIMinutesMonthly: user},
		quota.ScopeRepo: quota.Resources{quota.ResourceCIMinutesMonthly: repo},
	}
}

type testClock struct {
	mu sync.Mutex
	t  time.Time
}

func newTestClock(t time.Time) *testClock { return &testClock{t: t} }

func (c *testClock) Now() time.Time {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.t
}

func (c *testClock) Set(t time.Time) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.t = t
}

func recordMinutes(t *testing.T, qs *QuotaStore, usageID string, id quota.Identity, minutes int64) {
	t.Helper()
	if err := qs.RecordMinutes(context.Background(), usageID, id, minutes); err != nil {
		t.Fatal(err)
	}
}

func requireMinutesDenied(t *testing.T, qs *QuotaStore, id quota.Identity) *quota.MinutesDenial {
	t.Helper()
	err := qs.CheckMinutes(context.Background(), id)
	var denial *quota.MinutesDenial
	if !errors.As(err, &denial) {
		t.Fatalf("CheckMinutes = %v, want a minutes denial", err)
	}
	if !errors.Is(err, quota.ErrDenied) {
		t.Fatalf("denial %v does not match quota.ErrDenied", err)
	}
	return denial
}

func requireMinutesAllowed(t *testing.T, qs *QuotaStore, id quota.Identity) {
	t.Helper()
	if err := qs.CheckMinutes(context.Background(), id); err != nil {
		t.Fatalf("CheckMinutes = %v, want allowed", err)
	}
}

func TestMinutesAccumulateOnOwnerAndRepo(t *testing.T) {
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(100, 100))

	recordMinutes(t, qs, "wf-1", alice1, 3)
	recordMinutes(t, qs, "wf-2", alice1, 4)
	recordMinutes(t, qs, "wf-3", alice2, 5)

	usages, err := qs.ListUsage(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	got := map[string]int64{}
	for _, u := range usages {
		if u.Resource == quota.ResourceCIMinutesMonthly {
			got[string(u.Scope)+":"+u.DID] = u.Used
		}
	}
	want := map[string]int64{
		"user:" + alice1.OwnerDID: 12,
		"repo:" + alice1.RepoDID:  7,
		"repo:" + alice2.RepoDID:  5,
	}
	if len(got) != len(want) {
		t.Fatalf("usage = %v, want %v", got, want)
	}
	for k, v := range want {
		if got[k] != v {
			t.Fatalf("usage = %v, want %v", got, want)
		}
	}
}

func TestMinutesDeniedOnceTheRepoIsUsedUp(t *testing.T) {
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(0, 10))

	recordMinutes(t, qs, "wf-1", alice1, 9)
	requireMinutesAllowed(t, qs, alice1)

	recordMinutes(t, qs, "wf-2", alice1, 2)
	denial := requireMinutesDenied(t, qs, alice1)
	if denial.Scope != quota.ScopeRepo || denial.Used != 11 || denial.Limit != 10 || denial.Reason() != quota.ReasonRepoLimit {
		t.Fatalf("denial = %+v", denial)
	}
	requireMinutesAllowed(t, qs, alice2)
}

func TestMinutesDeniedOnceTheOwnerIsUsedUpAcrossRepos(t *testing.T) {
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(10, 0))

	recordMinutes(t, qs, "wf-1", alice1, 6)
	recordMinutes(t, qs, "wf-2", alice2, 4)

	for _, id := range []quota.Identity{alice1, alice2} {
		denial := requireMinutesDenied(t, qs, id)
		if denial.Scope != quota.ScopeUser || denial.Used != 10 || denial.Limit != 10 || denial.Reason() != quota.ReasonUserLimit {
			t.Fatalf("denial = %+v", denial)
		}
	}
}

func TestMinutesDenialMessageNamesUsageAndReset(t *testing.T) {
	clock := newTestClock(time.Date(2026, time.October, 17, 12, 0, 0, 0, time.UTC))
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(3000, 0))
	qs.now = clock.Now

	recordMinutes(t, qs, "wf-1", alice1, 3000)
	got := requireMinutesDenied(t, qs, alice1).Error()
	want := "monthly CI minutes used up (owner): 3000 of 3000, resets 2026-11-01 00:00 UTC"
	if got != want {
		t.Fatalf("message = %q, want %q", got, want)
	}
}

func TestMinutesUnlimitedWhenUnsetOrZero(t *testing.T) {
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(0, 0))

	recordMinutes(t, qs, "wf-1", alice1, 1_000_000)
	requireMinutesAllowed(t, qs, alice1)
}

func TestMinutesOverrideBeatsDefaultAndNullMeansUnlimited(t *testing.T) {
	ctx := context.Background()
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(10, 0))

	recordMinutes(t, qs, "wf-1", alice1, 10)
	requireMinutesDenied(t, qs, alice1)

	if err := qs.SetLimit(ctx, alice1.OwnerDID, quota.ResourceCIMinutesMonthly, 20); err != nil {
		t.Fatal(err)
	}
	requireMinutesAllowed(t, qs, alice1)

	recordMinutes(t, qs, "wf-2", alice1, 10)
	requireMinutesDenied(t, qs, alice1)

	if err := qs.SetLimit(ctx, alice1.OwnerDID, quota.ResourceCIMinutesMonthly, 0); err != nil {
		t.Fatal(err)
	}
	requireMinutesAllowed(t, qs, alice1)
}

func TestMinutesResetWhenTheMonthRollsOver(t *testing.T) {
	clock := newTestClock(time.Date(2026, time.October, 31, 23, 59, 0, 0, time.UTC))
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(10, 0))
	qs.now = clock.Now

	recordMinutes(t, qs, "wf-1", alice1, 10)
	requireMinutesDenied(t, qs, alice1)

	clock.Set(time.Date(2026, time.November, 1, 0, 0, 0, 0, time.UTC))
	requireMinutesAllowed(t, qs, alice1)

	recordMinutes(t, qs, "wf-2", alice1, 4)
	usages, err := qs.ListUsage(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	for _, u := range usages {
		if u.Resource == quota.ResourceCIMinutesMonthly && u.Scope == quota.ScopeUser && u.Used != 4 {
			t.Fatalf("november usage = %d, want 4 and nothing carried over", u.Used)
		}
	}

	var october int64
	start, _ := quota.PeriodMonthly.Window(time.Date(2026, time.October, 31, 0, 0, 0, 0, time.UTC))
	if err := qs.db.QueryRow(`
		SELECT used FROM quota_usage_periods WHERE did = ? AND resource = ? AND period_start = ?
	`, alice1.OwnerDID, quota.ResourceCIMinutesMonthly, start.Unix()).Scan(&october); err != nil || october != 10 {
		t.Fatalf("october usage = %d, %v, want 10", october, err)
	}
}

func TestMinutesRecordedExactlyOncePerUsageID(t *testing.T) {
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(100, 100))

	recordMinutes(t, qs, "wf-1", alice1, 3)
	recordMinutes(t, qs, "wf-1", alice1, 3)

	var wg sync.WaitGroup
	for range 8 {
		wg.Go(func() { _ = qs.RecordMinutes(context.Background(), "wf-2", alice1, 5) })
	}
	wg.Wait()

	var used int64
	if err := qs.db.QueryRow(`SELECT used FROM quota_usage_periods WHERE did = ?`, alice1.RepoDID).Scan(&used); err != nil || used != 8 {
		t.Fatalf("repo usage = %d, %v, want 8 (3 + 5, each counted once)", used, err)
	}
}

func TestMinutesChargeOneRowWhenRepoIsItsOwnOwner(t *testing.T) {
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(100, 100))
	self := quota.Identity{OwnerDID: "did:web:solo", RepoDID: "did:web:solo"}

	recordMinutes(t, qs, "wf-1", self, 7)

	var used int64
	if err := qs.db.QueryRow(`SELECT used FROM quota_usage_periods WHERE did = ?`, self.RepoDID).Scan(&used); err != nil || used != 7 {
		t.Fatalf("usage = %d, %v, want 7", used, err)
	}
}

func TestMinutesLedgerIsPruned(t *testing.T) {
	clock := newTestClock(time.Date(2026, time.January, 1, 0, 0, 0, 0, time.UTC))
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(0, 0))
	qs.now = clock.Now

	recordMinutes(t, qs, "old", alice1, 1)
	clock.Set(clock.Now().Add(minutesLedgerRetention + time.Hour))
	recordMinutes(t, qs, "new", alice1, 1)

	var n int
	if err := qs.db.QueryRow(`SELECT count(*) FROM quota_usage_ledger`).Scan(&n); err != nil || n != 1 {
		t.Fatalf("ledger rows = %d, %v, want only the recent one", n, err)
	}
}

func TestMinutesShowUpInMetricsSnapshot(t *testing.T) {
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(100, 10))

	recordMinutes(t, qs, "wf-1", alice1, 10)
	// metrics only finds subjects through an owner row
	if _, err := qs.db.Exec(`insert into quota_repo_owners (repo_did, owner_did) values (?, ?)`, alice1.RepoDID, alice1.OwnerDID); err != nil {
		t.Fatal(err)
	}

	snap, err := qs.MetricsSnapshot(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if got := snap.Usage[quota.ScopeUser][quota.ResourceCIMinutesMonthly]; got != 10 {
		t.Fatalf("user minutes used = %v, want 10", got)
	}
	if got := snap.Subjects[quota.ScopeRepo][quota.ResourceCIMinutesMonthly]["at_limit"]; got != 1 {
		t.Fatalf("repo subjects at limit = %d, want 1 (%v)", got, snap.Subjects[quota.ScopeRepo][quota.ResourceCIMinutesMonthly])
	}
	if got := snap.Subjects[quota.ScopeUser][quota.ResourceCIMinutesMonthly]["near_limit"]; got != 0 {
		t.Fatalf("user subjects near limit = %d, want 0", got)
	}
}

func TestDeleteQuotaStateForRepoDropsItsMinutes(t *testing.T) {
	database := newTestDB(t)
	qs := NewQuotaStore(database, minutesDefaults(0, 0))

	recordMinutes(t, qs, "wf-1", alice1, 5)
	if err := database.DeleteQuotaStateForRepo(context.Background(), alice1.RepoDID); err != nil {
		t.Fatal(err)
	}

	var n int
	if err := database.QueryRow(`SELECT count(*) FROM quota_usage_periods WHERE did = ?`, alice1.RepoDID).Scan(&n); err != nil || n != 0 {
		t.Fatalf("repo usage rows = %d, %v, want none", n, err)
	}
	if err := database.QueryRow(`SELECT count(*) FROM quota_usage_periods WHERE did = ?`, alice1.OwnerDID).Scan(&n); err != nil || n != 1 {
		t.Fatalf("owner usage rows = %d, %v, want the owner's kept", n, err)
	}
}

func TestRecoverBillsNothingForOrphanedWorkflows(t *testing.T) {
	ctx := context.Background()
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(100, 100))

	res, err := qs.Reserve(ctx, quota.ReserveRequest{
		Kind:      quota.KindWorkflow,
		Key:       "wf-1",
		Identity:  alice1,
		Resources: quota.Resources{quota.ResourceWorkflows: 1},
	})
	if err != nil || !res.Allowed {
		t.Fatalf("Reserve = %+v, %v", res, err)
	}
	if _, err := qs.Recover(ctx, nil); err != nil {
		t.Fatal(err)
	}

	var n int
	if err := qs.db.QueryRow(`SELECT count(*) FROM quota_usage_periods`).Scan(&n); err != nil || n != 0 {
		t.Fatalf("usage rows after recovery = %d, %v, want none", n, err)
	}
}

func TestMinutesUsageRowsOlderThanThirteenMonthsArePruned(t *testing.T) {
	clock := newTestClock(time.Date(2025, time.January, 15, 0, 0, 0, 0, time.UTC))
	qs := NewQuotaStore(newTestDB(t), minutesDefaults(0, 0))
	qs.now = clock.Now

	recordMinutes(t, qs, "old", alice1, 1)
	clock.Set(time.Date(2025, time.December, 15, 0, 0, 0, 0, time.UTC))
	recordMinutes(t, qs, "within-a-year", alice1, 1)
	var n int
	if err := qs.db.QueryRow(`SELECT count(*) FROM quota_usage_periods`).Scan(&n); err != nil || n != 4 {
		t.Fatalf("usage rows after eleven months = %d, %v, want both months kept", n, err)
	}

	clock.Set(time.Date(2026, time.March, 15, 0, 0, 0, 0, time.UTC))
	recordMinutes(t, qs, "new", alice1, 1)
	if err := qs.db.QueryRow(`SELECT count(*) FROM quota_usage_periods WHERE period_start < ?`,
		time.Date(2025, time.February, 1, 0, 0, 0, 0, time.UTC).Unix()).Scan(&n); err != nil || n != 0 {
		t.Fatalf("usage rows older than 13 months = %d, %v, want none", n, err)
	}
	if err := qs.db.QueryRow(`SELECT count(*) FROM quota_usage_periods`).Scan(&n); err != nil || n != 4 {
		t.Fatalf("usage rows = %d, %v, want december and march for both scopes", n, err)
	}
}
