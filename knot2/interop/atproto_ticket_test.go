//go:build interop

package interop

import (
	"bufio"
	"bytes"
	"context"
	"os"
	"testing"

	comatproto "github.com/bluesky-social/indigo/api/atproto"
	"github.com/bluesky-social/indigo/atproto/repo"
	"github.com/bluesky-social/indigo/atproto/syntax"
	indigoxrpc "github.com/bluesky-social/indigo/xrpc"
	"github.com/samber/lo"
	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"
	cbg "github.com/whyrusleeping/cbor-gen"
)

const ticketCollection = "org.tangled.track.ticket"
const patchCollection = "org.tangled.review.patch"

type ticketRecord struct {
	Records []struct {
		Uri   string `json:"uri"`
		Cid   string `json:"cid"`
		Value struct {
			Type         string `json:"$type"`
			State        string `json:"state"`
			TargetBranch string `json:"targetBranch"`
			Title        struct {
				Type string `json:"$type"`
				Text string `json:"text"`
			} `json:"title"`
			CreatedAt string `json:"createdAt"`
			Editor    string `json:"x-tngl-editor"`
		} `json:"value"`
	} `json:"records"`
}

type patchRecord struct {
	Uri   string `json:"uri"`
	Cid   string `json:"cid"`
	Value struct {
		Type   string `json:"$type"`
		Ticket string `json:"ticket"`
		Base   struct {
			Oid string `json:"oid"`
		} `json:"base"`
		Head struct {
			Oid string `json:"oid"`
		} `json:"head"`
		CreatedAt string `json:"createdAt"`
		Editor    string `json:"x-tngl-editor"`
	} `json:"value"`
}

func leafFields(t *testing.T, raw []byte) (stringFields, map[string]stringFields) {
	t.Helper()
	reader := bufio.NewReader(bytes.NewReader(raw))
	maj, pairs, err := cbg.CborReadHeader(reader)
	require.NoError(t, err, "the ticket leaf opens as a cbor map")
	require.Equal(t, byte(cbg.MajMap), maj, "the ticket leaf is a cbor map")
	flat := stringFields{}
	unions := map[string]stringFields{}
	for i := uint64(0); i < pairs; i++ {
		key, err := cbg.ReadString(reader)
		require.NoError(t, err, "the leaf's keys are text strings")
		head, err := reader.Peek(1)
		require.NoError(t, err, "every leaf field has a value")
		switch head[0] >> 5 {
		case cbg.MajTextString:
			value, err := cbg.ReadString(reader)
			require.NoError(t, err, "the leaf's %s is a text string", key)
			flat[key] = value
		case cbg.MajMap:
			union := stringFields{}
			require.NoError(t, union.UnmarshalCBOR(reader), "the leaf's %s is a map of text fields", key)
			unions[key] = union
		default:
			t.Fatalf("unexpected cbor major type %d for leaf field %s", head[0]>>5, key)
		}
	}
	return flat, unions
}

func TestKnotServesTicketsAndPatchesInTheOrgTangledShapes(t *testing.T) {
	ctx := context.Background()
	xc := knotClient(t)
	did, err := syntax.ParseDID(os.Getenv("KNOT_TEST_REPO_DID"))
	require.NoError(t, err, "KNOT_TEST_REPO_DID must be a did")
	ticketRkey, err := syntax.ParseRecordKey(os.Getenv("KNOT_TEST_TICKET_RKEY"))
	require.NoError(t, err, "KNOT_TEST_TICKET_RKEY must be a record key")
	ticketCID := os.Getenv("KNOT_TEST_TICKET_CID")
	require.NotEmpty(t, ticketCID, "KNOT_TEST_TICKET_CID must be the cid the write returned")
	patchRkey, err := syntax.ParseRecordKey(os.Getenv("KNOT_TEST_PATCH_RKEY"))
	require.NoError(t, err, "KNOT_TEST_PATCH_RKEY must be a record key")
	patchCID := os.Getenv("KNOT_TEST_PATCH_CID")
	require.NotEmpty(t, patchCID, "KNOT_TEST_PATCH_CID must be the cid the write returned")
	title := os.Getenv("KNOT_TEST_TICKET_TITLE")
	editor := os.Getenv("KNOT_TEST_EDITOR")
	var tickets ticketRecord
	err = xc.LexDo(ctx, indigoxrpc.Query, "", "com.atproto.repo.listRecords", map[string]any{
		"repo":       did.String(),
		"collection": ticketCollection,
		"limit":      50,
	}, nil, &tickets)
	require.NoError(t, err, "repo.listRecords pages the ticket collection")
	found := false
	for _, row := range tickets.Records {
		if row.Uri != "at://"+did.String()+"/"+ticketCollection+"/"+ticketRkey.String() {
			continue
		}
		found = true
		assert.Equal(t, ticketCID, row.Cid, "the listed ticket has the cid the write returned")
		assert.Equal(t, ticketCollection, row.Value.Type)
		assert.Equal(t, "org.tangled.markup.markdown#inline", row.Value.Title.Type,
			"a ticket's title is the inline markdown union")
		assert.Contains(t, []string{"open", "closed", "completed"}, row.Value.State,
			"a ticket's state is one of the three track.defs tokens")
		assert.Equal(t, title, row.Value.Title.Text, "the served ticket keeps the written title")
		assert.NotEmpty(t, row.Value.CreatedAt)
		assert.Equal(t, editor, row.Value.Editor, "the knot serves the undeclared editor field")
	}
	assert.True(t, found, "the wanted ticket must be among the listed records")

	var patch patchRecord
	err = xc.LexDo(ctx, indigoxrpc.Query, "", "com.atproto.repo.getRecord", map[string]any{
		"repo":       did.String(),
		"collection": patchCollection,
		"rkey":       patchRkey.String(),
	}, nil, &patch)
	require.NoError(t, err, "repo.getRecord serves the patch's at-uri")
	assert.Equal(t, patchCollection, patch.Value.Type)
	assert.Equal(t, patchCID, patch.Cid, "the served patch has the cid the write returned")
	assert.Equal(t, patchRkey.String(), patch.Cid,
		"a patch's record key is the CID of its own record")
	assert.NotEmpty(t, patch.Value.Ticket, "a patch cites its ticket's rkey")
	for _, oid := range []string{patch.Value.Base.Oid, patch.Value.Head.Oid} {
		length := len(oid)
		assert.Contains(t, []int{40, 64}, length, "a patch's oids are hex object ids: %s", oid)
	}

	collection, err := syntax.ParseNSID(ticketCollection)
	require.NoError(t, err, "the ticket collection must parse as an nsid")
	repoCar, err := comatproto.SyncGetRepo(ctx, xc, did.String(), "")
	require.NoError(t, err, "sync.getRepo serves the ticket tree")
	_, full, err := repo.LoadRepoFromCAR(ctx, bytes.NewReader(repoCar))
	require.NoError(t, err, "the whole tree loads from the getRepo car")
	raw, leafCID, err := full.GetRecordBytes(ctx, collection, ticketRkey)
	require.NoError(t, err, "getRepo serves the ticket leaf like any other block")
	require.NotNil(t, leafCID)
	assert.Equal(t, ticketCID, leafCID.String(), "the block walk resolves the cid the write returned")
	stored, unions := leafFields(t, raw)
	assert.Equal(t, ticketCollection, stored["$type"])
	assert.Contains(t, []string{"open", "closed", "completed"}, stored["state"],
		"a ticket's state is one of the three track.defs tokens")
	assert.Equal(t, editor, stored["x-tngl-editor"], "the block must identify who wrote it")
	storedTitle, ok := unions["title"]
	require.True(t, ok, "the leaf stores the title as the inline markup union")
	assert.Equal(t, "org.tangled.markup.markdown#inline", storedTitle["$type"])
	assert.Equal(t, title, storedTitle["text"], "the block bytes keep the written title")

	blocksCar, err := comatproto.SyncGetBlocks(ctx, xc, []string{ticketCID}, did.String())
	require.NoError(t, err, "sync.getBlocks serves the ticket leaf by cid")
	assert.Contains(t, string(blocksCar), "a forest", "the leaf must come back by cid")

	describe, err := comatproto.RepoDescribeRepo(ctx, xc, did.String())
	require.NoError(t, err, "repo.describeRepo serves the knot's repo")
	collections := lo.Map(describe.Collections, func(row string, _ int) string { return row })
	assert.Contains(t, collections, ticketCollection, "describeRepo lists the ticket collection")
	assert.Contains(t, collections, patchCollection, "describeRepo lists the patch collection")
}
