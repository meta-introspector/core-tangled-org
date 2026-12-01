package db

import (
	"context"
	"fmt"
	"strings"
	"testing"
)

func TestTotalIsCountedOnceForAListing(t *testing.T) {
	d := newTestDB(t)
	ctx := context.Background()
	const repo = "did:plc:totals"
	for i := range 5 {
		seedPipeline(t, d, fmt.Sprintf("early-%d", i), repo, "push")
	}

	_, cursor, total, err := d.QueryPipelines(ctx, repo, nil, "", nil, 2, true)
	if err != nil || total != 5 || cursor == "" {
		t.Fatalf("first page: total %d, cursor %q (%v), want 5 and a cursor", total, cursor, err)
	}
	for i := range 3 {
		seedPipeline(t, d, fmt.Sprintf("late-%d", i), repo, "push")
	}

	_, _, total, err = d.QueryPipelines(ctx, repo, nil, cursor, nil, 2, true)
	if err != nil || total != 5 {
		t.Fatalf("second page total = %d (%v), want the 5 the first page counted", total, err)
	}

	plain, _, _ := strings.Cut(cursor, ":")
	if _, _, total, err = d.QueryPipelines(ctx, repo, nil, plain, nil, 2, true); err != nil || total != 8 {
		t.Fatalf("plain cursor total = %d (%v), want 8", total, err)
	}
}

func TestQueryPipelinesDoesNotReuseAMemberCountForPublicHistory(t *testing.T) {
	d := newTestDB(t)
	ctx := context.Background()
	const repo = "did:plc:history"
	if err := d.SetRepoPrivate(repo, true); err != nil {
		t.Fatal(err)
	}
	seedPipeline(t, d, "private-run", repo, "push")
	if err := d.SetRepoPrivate(repo, false); err != nil {
		t.Fatal(err)
	}
	seedPipeline(t, d, "public-run", repo, "push")
	_, cursor, total, err := d.QueryPipelines(ctx, repo, nil, "", nil, 1, true)
	if err != nil || cursor == "" || total != 2 {
		t.Fatalf("member page: total %d, cursor %q (%v)", total, cursor, err)
	}
	records, _, total, err := d.QueryPipelines(ctx, repo, nil, cursor, nil, 1, false)
	if err != nil || total != 1 || len(records) != 0 {
		t.Fatalf("public next page with member cursor: %d records, total %d (%v)", len(records), total, err)
	}
}
