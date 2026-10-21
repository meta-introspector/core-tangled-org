package db

import (
	"testing"
	"time"
)

func TestRecordPushIsFirstOnlyOnce(t *testing.T) {
	d := newTestDB(t)
	now := time.Now()

	for i, want := range []bool{true, false} {
		first, err := d.RecordPush("did:plc:a", "refs/heads/main", "old", "new", now)
		if err != nil || first != want {
			t.Fatalf("record %d = %v, %v, want %v", i, first, err, want)
		}
	}
	if first, err := d.RecordPush("did:plc:a", "refs/heads/dev", "old", "new", now); err != nil || !first {
		t.Fatalf("another ref = %v, %v, want a new push", first, err)
	}
}

func TestPruneRepoPushesKeepsTheRecentOnes(t *testing.T) {
	d := newTestDB(t)
	now := time.Now()
	if _, err := d.RecordPush("did:plc:a", "refs/heads/old", "o", "n", now.Add(-5*24*time.Hour)); err != nil {
		t.Fatal(err)
	}
	if _, err := d.RecordPush("did:plc:a", "refs/heads/new", "o", "n", now); err != nil {
		t.Fatal(err)
	}

	if n, err := d.PruneRepoPushes(now.Add(-4 * 24 * time.Hour)); err != nil || n != 1 {
		t.Fatalf("pruned %d, %v, want the one old push", n, err)
	}
	if first, _ := d.RecordPush("did:plc:a", "refs/heads/new", "o", "n", now); first {
		t.Fatal("the recent push was forgotten")
	}
}

func TestDeleteReposByDidForgetsItsPushes(t *testing.T) {
	d := newTestDB(t)
	if _, err := d.RecordPush("did:plc:a", "refs/heads/main", "o", "n", time.Now()); err != nil {
		t.Fatal(err)
	}
	if err := d.DeleteReposByDid("did:plc:a"); err != nil {
		t.Fatal(err)
	}
	if first, _ := d.RecordPush("did:plc:a", "refs/heads/main", "o", "n", time.Now()); !first {
		t.Fatal("a wiped repo's push is still remembered")
	}
}
