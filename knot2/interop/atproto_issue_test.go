package interop

import (
	"bytes"
	"context"
	"fmt"
	"io"
	"os"
	"testing"

	comatproto "github.com/bluesky-social/indigo/api/atproto"
	"github.com/bluesky-social/indigo/atproto/syntax"
	"github.com/samber/lo"
	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"
	cbg "github.com/whyrusleeping/cbor-gen"
	"tangled.org/core/api/tangled"
)

type stringFields map[string]string

func (fields stringFields) UnmarshalCBOR(r io.Reader) error {
	maj, count, err := cbg.CborReadHeader(r)
	if err != nil {
		return err
	}
	if maj != cbg.MajMap {
		return fmt.Errorf("expected a cbor map, got major type %d", maj)
	}
	return fields.read(r, count)
}

func (fields stringFields) read(r io.Reader, remaining uint64) error {
	if remaining == 0 {
		return nil
	}
	key, err := cbg.ReadString(r)
	if err != nil {
		return err
	}
	value, err := cbg.ReadString(r)
	if err != nil {
		return err
	}
	fields[key] = value
	return fields.read(r, remaining-1)
}

func TestKnotServesIssueUnderRepositoryDid(t *testing.T) {
	ctx := context.Background()
	xc := knotClient(t)
	did, err := syntax.ParseDID(os.Getenv("KNOT_TEST_REPO_DID"))
	require.NoError(t, err, "KNOT_TEST_REPO_DID must be a did")
	collection, err := syntax.ParseNSID("sh.tangled.repo.issue")
	require.NoError(t, err, "the issue collection must parse as an nsid")
	rkey, err := syntax.ParseRecordKey(os.Getenv("KNOT_TEST_ISSUE_RKEY"))
	require.NoError(t, err, "KNOT_TEST_ISSUE_RKEY must be a record key")
	editor := os.Getenv("KNOT_TEST_EDITOR")

	dir := directory(t, "KNOT_TEST_REPO_DID", "KNOT_TEST_REPO_DID_DOC")
	_, full, recordCID := provenRecord(t, ctx, xc, dir, did, collection, rkey)
	assert.Equal(t, os.Getenv("KNOT_TEST_ISSUE_CID"), recordCID.String(), "the cid the write answered should be the one in the tree")

	raw, _, err := full.GetRecordBytes(ctx, collection, rkey)
	require.NoError(t, err, "getRepo serves the issue leaf like any other block")
	stored := stringFields{}
	require.NoError(t, stored.UnmarshalCBOR(bytes.NewReader(raw)))
	assert.Equal(t, collection.String(), stored["$type"])
	assert.Equal(t, did.String(), stored["repo"])
	assert.Equal(t, "kelp", stored["title"])
	assert.Equal(t, "a forest", stored["body"])
	assert.Equal(t, editor, stored["x-tngl-editor"], "the block must identify who wrote it")

	blocksCar, err := comatproto.SyncGetBlocks(ctx, xc, []string{recordCID.String()}, did.String())
	require.NoError(t, err, "sync.getBlocks answers the leaf by cid")
	assert.Contains(t, string(blocksCar), "a forest", "the leaf must come back by cid")

	records, err := comatproto.RepoListRecords(ctx, xc, collection.String(), "", 50, did.String(), false)
	require.NoError(t, err, "repo.listRecords pages the collection")
	require.Len(t, records.Records, 1)
	assert.Equal(t, "at://"+did.String()+"/"+collection.String()+"/"+rkey.String(), records.Records[0].Uri)
	issue, ok := records.Records[0].Value.Val.(*tangled.RepoIssue)
	require.True(t, ok, "the value decodes as the generated lexicon type")
	assert.Equal(t, "kelp", issue.Title)
	require.NotNil(t, issue.Body)
	assert.Equal(t, "a forest", *issue.Body)
	assert.Equal(t, did.String(), issue.Repo)

	record, err := comatproto.RepoGetRecord(ctx, xc, "", collection.String(), did.String(), rkey.String())
	require.NoError(t, err, "repo.getRecord answers the at-uri")
	require.NotNil(t, record.Cid)
	assert.Equal(t, recordCID.String(), *record.Cid)

	describe, err := comatproto.RepoDescribeRepo(ctx, xc, did.String())
	require.NoError(t, err)
	assert.Contains(t, lo.Map(describe.Collections, func(row string, _ int) string { return row }), collection.String())
}
