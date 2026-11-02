package db

import (
	"context"
	"testing"

	"tangled.org/core/spindle/quota"
)

func TestDropUnindexedNixChargesKeepsAtticPaths(t *testing.T) {
	ctx := context.Background()
	d := newTestDB(t)
	qs := NewQuotaStore(d, nil)

	putNix(t, qs, alice1, 1, 5)
	for _, a := range []struct {
		kind, key string
		storePath any
		amount    int64
	}{
		{string(quota.KindNixCache), "nar/aaa.nar.zst", nil, 100},
		{string(quota.KindNixCache), "nar/bbb.nar.zst", "/nix/store/bbb-y", 20},
		{string(quota.KindGenericCache), "entry-id", nil, 7},
	} {
		if _, err := d.Exec(`
			insert into quota_allocations (repo_did, resource, kind, key, amount, store_path) values (?, ?, ?, ?, ?, ?)`,
			alice2.RepoDID, quota.ResourceCacheStorageBytes, a.kind, a.key, a.amount, a.storePath); err != nil {
			t.Fatal(err)
		}
	}

	dropped, bytes, err := qs.DropUnindexedNixCharges(ctx)
	if err != nil || dropped != 2 || bytes != 120 {
		t.Fatalf("DropUnindexedNixCharges = %d, %d, %v; want both upload url charges, 120 bytes", dropped, bytes, err)
	}
	rows, err := d.Query(`select kind, key from quota_allocations order by key`)
	if err != nil {
		t.Fatal(err)
	}
	defer rows.Close()
	var left []string
	for rows.Next() {
		var kind, key string
		if err := rows.Scan(&kind, &key); err != nil {
			t.Fatal(err)
		}
		left = append(left, kind+" "+key)
	}
	if len(left) != 2 || left[0] != "generic_cache entry-id" || left[1] != "nix_cache "+quota.NixCacheKey(nixCache, nixHash(1)) {
		t.Fatalf("left %v, want the attic path and the cache entry", left)
	}
	if dropped, _, err := qs.DropUnindexedNixCharges(ctx); err != nil || dropped != 0 {
		t.Fatalf("second run dropped %d, %v; want nothing", dropped, err)
	}
}
