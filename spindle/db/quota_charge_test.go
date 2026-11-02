package db

import (
	"context"
	"testing"

	"tangled.org/core/spindle/quota"
)

func chargeGeneric(t *testing.T, qs *QuotaStore, key string, amount int64, commit bool) quota.Reservation {
	t.Helper()
	ctx := context.Background()
	tx, err := qs.db.BeginTx(ctx, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer tx.Rollback()
	res, err := qs.ChargeTx(ctx, tx, quota.ReserveRequest{
		Kind:      quota.KindGenericCache,
		Key:       key,
		Identity:  alice1,
		Resources: quota.Resources{quota.ResourceCacheStorageBytes: amount},
	})
	if err != nil {
		t.Fatal(err)
	}
	if commit {
		if err := tx.Commit(); err != nil {
			t.Fatal(err)
		}
	}
	return res
}

func genericCharged(t *testing.T, d *DB) (count, amount int64) {
	t.Helper()
	if err := d.QueryRow(`
		select count(*), coalesce(sum(amount), 0) from quota_allocations where kind = ?
	`, quota.KindGenericCache).Scan(&count, &amount); err != nil {
		t.Fatal(err)
	}
	var pending int64
	if err := d.QueryRow(`select count(*) from quota_reservations`).Scan(&pending); err != nil {
		t.Fatal(err)
	}
	if pending != 0 {
		t.Fatalf("%d reservations left behind", pending)
	}
	return count, amount
}

func TestChargeTxLandsWithTheCallersTransaction(t *testing.T) {
	d := newTestDB(t)
	qs := NewQuotaStore(d, cacheDefaults(0, 100))

	if res := chargeGeneric(t, qs, "too-big", 101, true); res.Allowed || res.Temporary {
		t.Fatalf("an entry over the limit was not refused for good: %+v", res)
	}
	if res := chargeGeneric(t, qs, "rolled-back", 10, false); !res.Allowed {
		t.Fatalf("charge refused: %+v", res)
	}
	if count, _ := genericCharged(t, d); count != 0 {
		t.Fatalf("a rolled back charge left %d allocations", count)
	}
	if res := chargeGeneric(t, qs, "kept", 10, true); !res.Allowed {
		t.Fatalf("charge refused: %+v", res)
	}
	if count, amount := genericCharged(t, d); count != 1 || amount != 10 {
		t.Fatalf("allocations = %d (%d bytes), want 1 (10 bytes)", count, amount)
	}
}
