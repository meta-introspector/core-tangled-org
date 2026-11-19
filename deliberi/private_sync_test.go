package deliberi

import (
	"context"
	"errors"
	"testing"

	deldb "tangled.org/core/deliberi/db"
	"tangled.org/core/jetstream"
)

func saveWatermark(rev string) writer {
	return func(x deldb.Execer) error { return deldb.SaveWatermark(x, repoDid, rev) }
}

func TestPrivateOpsSaveTheirOwnPositionNotTheCursor(t *testing.T) {
	i := newTestIngester(t, fakeBobbin{})
	markPrivate(t, i)

	err := i.applyPrivate(context.Background(), ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, ""), saveWatermark("r2"))
	if err != nil {
		t.Fatal(err)
	}

	if _, ok, _ := deldb.GetCursor(i.db); ok {
		t.Error("a private event moved the jetstream cursor")
	}
	if got, _ := deldb.GetWatermark(i.db, repoDid); got != "r2" {
		t.Errorf("watermark = %q, want r2", got)
	}
	if got := countFor(t, i, ownerDid); got != 1 {
		t.Errorf("owner rows = %d, want 1", got)
	}
}

func TestPrivateOpAndItsPositionCommitTogether(t *testing.T) {
	i := newTestIngester(t, fakeBobbin{})
	markPrivate(t, i)
	broken := errors.New("disk full")

	err := i.applyPrivate(context.Background(), ticketFrame(jetstream.CommitOperationCreate, "r2", "open", editorDid, ""),
		func(deldb.Execer) error { return broken })

	if !errors.Is(err, broken) {
		t.Fatalf("err = %v, want the position's", err)
	}
	if got := countFor(t, i, ownerDid); got != 0 {
		t.Errorf("owner rows = %d, want the event rolled back", got)
	}
	if _, _, err := deldb.GetIngested(i.db, ticketUri); err == nil {
		t.Error("the rev was kept without its position")
	}
}
