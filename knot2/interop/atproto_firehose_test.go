//go:build interop

package interop

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"testing"
	"time"

	comatproto "github.com/bluesky-social/indigo/api/atproto"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/gorilla/websocket"
	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"
	cbg "github.com/whyrusleeping/cbor-gen"
)

func readStreamHeader(r io.Reader) (string, error) {
	maj, count, err := cbg.CborReadHeader(r)
	if err != nil {
		return "", err
	}
	if maj != cbg.MajMap {
		return "", fmt.Errorf("expected a cbor map header, got major type %d", maj)
	}
	msgType := ""
	for range count {
		key, err := cbg.ReadString(r)
		if err != nil {
			return "", err
		}
		switch key {
		case "op":
			if _, _, err := cbg.CborReadHeader(r); err != nil {
				return "", err
			}
		case "t":
			if msgType, err = cbg.ReadString(r); err != nil {
				return "", err
			}
		default:
			return "", fmt.Errorf("unknown header field %q", key)
		}
	}
	return msgType, nil
}

type firehoseFrame struct {
	MsgType  string
	Commit   *comatproto.SyncSubscribeRepos_Commit
	Sync     *comatproto.SyncSubscribeRepos_Sync
	Identity *comatproto.SyncSubscribeRepos_Identity
	Account  *comatproto.SyncSubscribeRepos_Account
	Info     *comatproto.SyncSubscribeRepos_Info
}

func nextFrame(t *testing.T, conn *websocket.Conn) firehoseFrame {
	t.Helper()
	require.NoError(t, conn.SetReadDeadline(time.Now().Add(15*time.Second)))
	messageType, data, err := conn.ReadMessage()
	require.NoError(t, err)
	require.Equal(t, websocket.BinaryMessage, messageType)
	reader := bytes.NewReader(data)
	msgType, err := readStreamHeader(reader)
	require.NoError(t, err, "frame % x", data)
	frame := firehoseFrame{MsgType: msgType}
	switch msgType {
	case "#commit":
		var evt comatproto.SyncSubscribeRepos_Commit
		require.NoError(t, evt.UnmarshalCBOR(reader))
		frame.Commit = &evt
	case "#sync":
		var evt comatproto.SyncSubscribeRepos_Sync
		require.NoError(t, evt.UnmarshalCBOR(reader))
		frame.Sync = &evt
	case "#identity":
		var evt comatproto.SyncSubscribeRepos_Identity
		require.NoError(t, evt.UnmarshalCBOR(reader))
		frame.Identity = &evt
	case "#account":
		var evt comatproto.SyncSubscribeRepos_Account
		require.NoError(t, evt.UnmarshalCBOR(reader))
		frame.Account = &evt
	case "#info":
		var evt comatproto.SyncSubscribeRepos_Info
		require.NoError(t, evt.UnmarshalCBOR(reader))
		frame.Info = &evt
	default:
		t.Fatalf("unknown frame type %q", msgType)
	}
	require.Zero(t, reader.Len(), "a frame holds exactly two objects")
	return frame
}

func authedPost(t *testing.T, path, token string, body any) map[string]any {
	t.Helper()
	encoded, err := json.Marshal(body)
	require.NoError(t, err)
	request, err := http.NewRequest(
		http.MethodPost,
		os.Getenv("KNOT_TEST_BASE_URL")+path,
		bytes.NewReader(encoded),
	)
	require.NoError(t, err)
	request.Header.Set("Content-Type", "application/json")
	request.Header.Set("Authorization", "Bearer "+token)
	response, err := http.DefaultClient.Do(request)
	require.NoError(t, err)
	defer response.Body.Close()
	raw, err := io.ReadAll(response.Body)
	require.NoError(t, err)
	require.Equal(
		t,
		http.StatusOK,
		response.StatusCode,
		"%s answered %s: %s",
		path,
		response.Status,
		string(raw),
	)
	decoded := map[string]any{}
	if len(raw) > 0 {
		require.NoError(t, json.Unmarshal(raw, &decoded))
	}
	return decoded
}

func TestKnotServesSubscribeRepos(t *testing.T) {
	base := os.Getenv("KNOT_TEST_BASE_URL")
	require.NotEmpty(t, base, "KNOT_TEST_BASE_URL is the knot under test")
	createToken := os.Getenv("KNOT_TEST_CREATE_TOKEN")
	require.NotEmpty(t, createToken, "KNOT_TEST_CREATE_TOKEN holds the create-scope token")
	deleteToken := os.Getenv("KNOT_TEST_DELETE_TOKEN")
	require.NotEmpty(t, deleteToken, "KNOT_TEST_DELETE_TOKEN holds the delete-scope token")
	endpoint := "ws://" + strings.TrimPrefix(base, "http://") + "/xrpc/com.atproto.sync.subscribeRepos"
	conn, _, err := websocket.DefaultDialer.DialContext(context.Background(), endpoint, nil)
	require.NoError(t, err)
	defer conn.Close()

	created := authedPost(t, "/xrpc/org.tangled.repo.createRepo", createToken, map[string]any{
		"name": "limpet",
	})
	repoDid, _ := created["did"].(string)
	require.NotEmpty(t, repoDid, "create named the repository it minted: %v", created)

	identity := nextFrame(t, conn)
	require.NotNil(t, identity.Identity)
	assert.Equal(t, repoDid, identity.Identity.Did)
	assert.Greater(t, identity.Identity.Seq, int64(0))
	assert.Nil(t, identity.Identity.Handle, "the knot names no handle it doesn't answer for")

	account := nextFrame(t, conn)
	require.NotNil(t, account.Account)
	assert.Equal(t, repoDid, account.Account.Did)
	assert.True(t, account.Account.Active)
	assert.Nil(t, account.Account.Status)

	commit := nextFrame(t, conn)
	require.NotNil(t, commit.Commit)
	genesis := commit.Commit
	assert.Equal(t, repoDid, genesis.Repo)
	assert.Len(t, genesis.Ops, 1, "a fresh account's first commit is its refs record")
	assert.False(t, genesis.Rebase)
	assert.False(t, genesis.TooBig)
	assert.Nil(t, genesis.Since, "a genesis commit names no predecessor")
	assert.Nil(t, genesis.PrevData, "a genesis commit omits prevData rather than nulling it")
	assert.Empty(t, genesis.Blobs)
	rev, err := syntax.ParseTID(genesis.Rev)
	require.NoError(t, err)
	assert.Equal(
		t,
		rev.Time().UnixMicro(),
		genesis.Seq,
		"the seq is the microsecond tick of the commit's own rev",
	)
	assert.NotEmpty(t, genesis.Blocks, "the commit frame includes its CAR")
	assert.NotEmpty(t, genesis.Commit.String())

	lastRev := genesis.Rev
	lastSeq := genesis.Seq
	sync := nextFrame(t, conn)
	for sync.Sync == nil {
		require.NotNil(t, sync.Commit, "creation only announces commits before the sync assertion")
		assert.Equal(t, repoDid, sync.Commit.Repo)
		assert.Less(t, lastSeq, sync.Commit.Seq, "creation's commits stay in seq order")
		lastRev, lastSeq = sync.Commit.Rev, sync.Commit.Seq
		sync = nextFrame(t, conn)
	}
	assert.Equal(t, repoDid, sync.Sync.Did)
	assert.Equal(t, lastRev, sync.Sync.Rev, "the sync frame asserts the last commit creation announced")
	assert.NotEmpty(t, sync.Sync.Blocks, "the sync frame includes the commit block")

	assert.Less(t, identity.Identity.Seq, account.Account.Seq, "identity precedes account")
	assert.Less(t, account.Account.Seq, genesis.Seq, "account precedes the genesis commit")
	assert.Less(t, genesis.Seq, sync.Sync.Seq, "the commit precedes its assertion")

	authedPost(t, "/xrpc/org.tangled.repo.deleteRepo", deleteToken, map[string]any{
		"repo":  repoDid,
		"force": true,
	})
	for range 10 {
		frame := nextFrame(t, conn)
		if frame.Account == nil || frame.Account.Did != repoDid {
			continue
		}
		assert.False(t, frame.Account.Active)
		require.NotNil(t, frame.Account.Status)
		assert.Equal(t, "deleted", *frame.Account.Status)
		return
	}
	t.Fatal("no account frame closed the lifecycle")
}
