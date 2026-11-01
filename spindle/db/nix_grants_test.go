package db

import (
	"context"
	"testing"
	"time"
)

func TestLongestLiveNixGrantIgnoresExpiredGrants(t *testing.T) {
	ctx := context.Background()
	qs := NewQuotaStore(newTestDB(t), nil)
	now := time.Now()
	// past the row the migration seeds for tokens minted before grants were recorded
	later := now.Add(7 * time.Hour)
	if life, err := qs.LongestLiveNixGrant(ctx, now); err != nil || life != 6*time.Hour+5*time.Minute {
		t.Fatalf("fresh store = %s, %v; want the seeded 6h5m", life, err)
	}
	for _, g := range []struct {
		expires time.Time
		life    time.Duration
	}{
		{later.Add(20 * time.Minute), 20 * time.Minute},
		{later.Add(time.Hour), time.Hour},
	} {
		if err := qs.RecordNixGrant(ctx, g.expires, g.life); err != nil {
			t.Fatal(err)
		}
	}
	for _, tt := range []struct {
		at   time.Time
		want time.Duration
	}{
		{later, time.Hour},
		{later.Add(30 * time.Minute), time.Hour},
		{later.Add(time.Hour + time.Second), 0},
	} {
		if life, err := qs.LongestLiveNixGrant(ctx, tt.at); err != nil || life != tt.want {
			t.Errorf("at +%s: longest live = %s, %v; want %s", tt.at.Sub(now), life, err, tt.want)
		}
	}
}

func TestRecordNixGrantDropsExpiredRows(t *testing.T) {
	ctx := context.Background()
	d := newTestDB(t)
	qs := NewQuotaStore(d, nil)
	now := time.Now()
	qs.now = func() time.Time { return now.Add(7 * time.Hour) }
	if err := qs.RecordNixGrant(ctx, now.Add(8*time.Hour), time.Hour); err != nil {
		t.Fatal(err)
	}
	var rows int
	if err := d.QueryRow(`select count(*) from nix_grants`).Scan(&rows); err != nil {
		t.Fatal(err)
	}
	if rows != 1 {
		t.Fatalf("%d grant rows, want only the live one", rows)
	}
}
