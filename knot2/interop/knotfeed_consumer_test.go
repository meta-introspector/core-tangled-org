//go:build interop

package interop

import (
	"context"
	"log/slog"
	"os"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/knotfeed"
	"tangled.org/core/tapc"
)

func knotfeedClient(t *testing.T, addr string, repoDid syntax.DID) (<-chan knotfeed.RecordOp, *atomic.Int64) {
	t.Helper()
	records := make(chan knotfeed.RecordOp, 16)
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
				select {
				case records <- op:
				default:
				}
			}
			return nil
		},
	}
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	go consumer.Run(ctx)
	return records, &cursor
}

func TestKnotfeedConsumerReadsRefRecords(t *testing.T) {
	addr := os.Getenv("KNOT_TEST_ADDR")
	require.NotEmpty(t, addr, "KNOT_TEST_ADDR is the knot's host:port")
	repoDid, err := syntax.ParseDID(os.Getenv("KNOT_TEST_REPO_DID"))
	require.NoError(t, err, "KNOT_TEST_REPO_DID is the pushed repository")
	wantSha := os.Getenv("KNOT_TEST_SHA")
	require.NotEmpty(t, wantSha, "KNOT_TEST_SHA is the pushed tip")

	records, cursor := knotfeedClient(t, addr, repoDid)
	deadline := time.After(60 * time.Second)
	for {
		select {
		case op := <-records:
			if op.Collection.String() != "org.tangled.git.refs" || op.Action != tapc.RecordCreateAction {
				continue
			}
			assert.Equal(t, "self", op.Rkey.String(), "the refs snapshot is a single self record")
			def, refs, err := knotfeed.DecodeRefsSnapshot(op.Bytes)
			require.NoError(t, err, "the frozen record envelope decodes")
			assert.Equal(t, "main", def, "the snapshot records the default branch")
			var mainSha string
			mainLines := 0
			for _, line := range strings.Split(string(refs), "\n") {
				line = strings.TrimSpace(line)
				if line == "" || line[0] == '#' || line[0] == '^' {
					continue
				}
				sha, name, ok := strings.Cut(line, " ")
				require.True(t, ok, "packed-refs lines pair an object id with a refname: %q", line)
				if name != "refs/heads/main" {
					continue
				}
				mainLines++
				mainSha = sha
			}
			require.Equal(t, 1, mainLines, "exactly one packed-refs line maps refs/heads/main")
			assert.Equal(t, wantSha, mainSha, "refs/heads/main maps to the pushed tip")
			require.Eventually(t, func() bool { return cursor.Load() >= int64(1) },
				5*time.Second, 10*time.Millisecond, "the consumer advanced its cursor")
			return
		case <-deadline:
			t.Fatal("no refs record arrived before the deadline")
		}
	}
}
