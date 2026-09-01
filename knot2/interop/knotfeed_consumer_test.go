package interop

import (
	"context"
	"log/slog"
	"os"
	"sync/atomic"
	"testing"
	"time"

	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/knotfeed"
	"tangled.org/core/tapc"
)

func TestKnotfeedConsumerReadsRefRecords(t *testing.T) {
	addr := os.Getenv("KNOT_TEST_ADDR")
	require.NotEmpty(t, addr, "KNOT_TEST_ADDR names the knot's host:port")
	repoDid, err := syntax.ParseDID(os.Getenv("KNOT_TEST_REPO_DID"))
	require.NoError(t, err, "KNOT_TEST_REPO_DID names the pushed repository")
	editor := os.Getenv("KNOT_TEST_EDITOR")
	require.NotEmpty(t, editor, "KNOT_TEST_EDITOR names the pushing account")
	wantSha := os.Getenv("KNOT_TEST_SHA")
	require.NotEmpty(t, wantSha, "KNOT_TEST_SHA names the pushed tip")

	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()

	records := make(chan knotfeed.RecordOp, 8)
	var cursor atomic.Int64
	consumer := &knotfeed.Consumer{
		Host:            addr,
		NoTLS:           true,
		ReplayFromStart: true,
		Logger:          slog.Default(),
		LoadCursor: func(context.Context) (knotfeed.Cursor, error) {
			return knotfeed.NewCursor(knotfeed.FeedAtproto, cursor.Load()), nil
		},
		StoreCursor: func(_ context.Context, cur knotfeed.Cursor) error {
			cursor.Store(cur.Seq())
			return nil
		},
		Handle: func(_ context.Context, message knotfeed.Message) error {
			if message.Type != knotfeed.TypeCommit || message.Commit == nil {
				return nil
			}
			if message.Commit.Repo != repoDid {
				return nil
			}
			for _, op := range message.Commit.Records {
				if op.Collection == knotfeed.GitRefCollection && op.Action == tapc.RecordCreateAction {
					select {
					case records <- op:
					default:
					}
				}
			}
			return nil
		},
	}
	go consumer.Run(ctx)

	select {
	case op := <-records:
		refname, ok := knotfeed.UnescapeRkey(op.Rkey)
		require.True(t, ok, "the record key %q decodes", op.Rkey)
		assert.Equal(t, "refs/heads/main", refname)
		rec, err := knotfeed.DecodeRefRecord(op.Bytes)
		require.NoError(t, err, "the frozen record envelope decodes")
		assert.Equal(t, wantSha, rec.Sha.String(), "the record carries the pushed tip")
		assert.Equal(t, editor, rec.Editor.String(), "the record names the pusher")
		require.Len(t, rec.PushOptions, 1)
		assert.Equal(t, "skip-ci", rec.PushOptions[0], "the push options ride the undeclared field")
		require.Eventually(t, func() bool { return cursor.Load() >= int64(1) },
			5*time.Second, 10*time.Millisecond, "the consumer advanced its cursor")
	case <-ctx.Done():
		t.Fatal("no ref record arrived before the deadline")
	}
}
