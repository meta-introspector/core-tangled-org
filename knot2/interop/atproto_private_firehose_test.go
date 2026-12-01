//go:build interop

package interop

import (
	"bytes"
	"context"
	"os"
	"strings"
	"testing"

	"github.com/gorilla/websocket"
	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"
)

func (frame firehoseFrame) repoDid() string {
	switch {
	case frame.Commit != nil:
		return frame.Commit.Repo
	case frame.Sync != nil:
		return frame.Sync.Did
	case frame.Identity != nil:
		return frame.Identity.Did
	case frame.Account != nil:
		return frame.Account.Did
	}
	return ""
}

func (frame firehoseFrame) blocks() []byte {
	switch {
	case frame.Commit != nil:
		return frame.Commit.Blocks
	case frame.Sync != nil:
		return frame.Sync.Blocks
	}
	return nil
}

func dialFirehose(t *testing.T, query string) *websocket.Conn {
	t.Helper()
	base := os.Getenv("KNOT_TEST_BASE_URL")
	endpoint := "ws://" + strings.TrimPrefix(base, "http://") + "/xrpc/com.atproto.sync.subscribeRepos" + query
	conn, _, err := websocket.DefaultDialer.DialContext(context.Background(), endpoint, nil)
	require.NoError(t, err)
	t.Cleanup(func() { conn.Close() })
	return conn
}

func drainUntilCommitOf(t *testing.T, conn *websocket.Conn, repoDid string) []firehoseFrame {
	t.Helper()
	var frames []firehoseFrame
	for {
		frame := nextFrame(t, conn)
		frames = append(frames, frame)
		if frame.Commit != nil && frame.Commit.Repo == repoDid {
			return frames
		}
	}
}

func assertNoPrivateRepo(t *testing.T, frames []firehoseFrame, privateDid, publicDid string, via string) {
	t.Helper()
	sawPublic := false
	for _, frame := range frames {
		assert.NotEqual(t, privateDid, frame.repoDid(), "%s: a %s frame names the private repo", via, frame.MsgType)
		assert.False(t, bytes.Contains(frame.blocks(), []byte(privateDid)), "%s: a %s frame carries the private did in its blocks", via, frame.MsgType)
		sawPublic = sawPublic || frame.repoDid() == publicDid
	}
	assert.True(t, sawPublic, "%s: the public repo's frames still flow", via)
}

func TestKnotFirehoseNeverShowsAPrivateRepoToAClient(t *testing.T) {
	require.NotEmpty(t, os.Getenv("KNOT_TEST_BASE_URL"), "KNOT_TEST_BASE_URL names the knot under test")
	tokens := strings.Split(os.Getenv("KNOT_TEST_CREATE_TOKENS"), ",")
	require.Len(t, tokens, 3, "KNOT_TEST_CREATE_TOKENS holds one create-scope token per repo")
	deleteToken := os.Getenv("KNOT_TEST_DELETE_TOKEN")
	require.NotEmpty(t, deleteToken)

	live := dialFirehose(t, "")

	created := func(token string, body map[string]any) string {
		made := authedPost(t, "/xrpc/org.tangled.repo.createRepo", token, body)
		did, _ := made["did"].(string)
		require.NotEmpty(t, did, "create named the repository it minted: %v", made)
		return did
	}
	privateDid := created(tokens[0], map[string]any{"name": "vault", "private": true})
	publicDid := created(tokens[1], map[string]any{"name": "reef"})
	authedPost(t, "/xrpc/org.tangled.repo.deleteRepo", deleteToken, map[string]any{
		"repo":  privateDid,
		"force": true,
	})
	canaryDid := created(tokens[2], map[string]any{"name": "driftwood"})
	require.NotEqual(t, privateDid, publicDid)

	assertNoPrivateRepo(t, drainUntilCommitOf(t, live, canaryDid), privateDid, publicDid, "live")
	replayed := dialFirehose(t, "?cursor=0")
	assertNoPrivateRepo(t, drainUntilCommitOf(t, replayed, canaryDid), privateDid, publicDid, "replay from cursor 0")
}
