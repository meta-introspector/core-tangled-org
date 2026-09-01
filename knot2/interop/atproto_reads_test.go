package interop

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"testing"
	"time"

	comatproto "github.com/bluesky-social/indigo/api/atproto"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/repo"
	"github.com/bluesky-social/indigo/atproto/syntax"
	indigoxrpc "github.com/bluesky-social/indigo/xrpc"
	"github.com/samber/lo"
	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"
	cbg "github.com/whyrusleeping/cbor-gen"
	"tangled.org/core/api/tangled"
)

type MemberInvite struct {
	CreatedAt string `json:"createdAt"`
	Editor    string `json:"x-tngl-editor"`
}

func (invite *MemberInvite) UnmarshalCBOR(r io.Reader) error {
	maj, count, err := cbg.CborReadHeader(r)
	if err != nil {
		return err
	}
	if maj != cbg.MajMap {
		return fmt.Errorf("expected a cbor map, got major type %d", maj)
	}
	return invite.readFields(r, count)
}

func (invite *MemberInvite) readFields(r io.Reader, remaining uint64) error {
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
	switch key {
	case "createdAt":
		invite.CreatedAt = value
	case "x-tngl-editor":
		invite.Editor = value
	}
	return invite.readFields(r, remaining-1)
}

func knotClient(t *testing.T) *indigoxrpc.Client {
	t.Helper()
	return &indigoxrpc.Client{
		Host:   os.Getenv("KNOT_TEST_BASE_URL"),
		Client: &http.Client{Timeout: 10 * time.Second},
	}
}

func knotDirectory(t *testing.T) identity.Directory {
	t.Helper()
	var doc identity.DIDDocument
	require.NoError(t, json.Unmarshal([]byte(os.Getenv("KNOT_TEST_DID_DOC")), &doc))
	require.Equal(t, os.Getenv("KNOT_TEST_DID"), doc.DID.String())
	dir := identity.NewMockDirectory()
	dir.Insert(identity.ParseIdentity(&doc))
	return dir
}

func TestKnotServesComAtprotoReads(t *testing.T) {
	ctx := context.Background()
	xc := knotClient(t)
	did := os.Getenv("KNOT_TEST_DID")
	collection := os.Getenv("KNOT_TEST_COLLECTION")
	rkey := os.Getenv("KNOT_TEST_RKEY")

	latest, err := comatproto.SyncGetLatestCommit(ctx, xc, did)
	require.NoError(t, err, "sync.getLatestCommit answers an unmodified client")
	assert.NotEmpty(t, latest.Rev)

	repoCar, err := comatproto.SyncGetRepo(ctx, xc, did, "")
	require.NoError(t, err, "sync.getRepo answers an unmodified client")

	commit, err := repo.VerifyCommitSignatureFromCar(ctx, knotDirectory(t), repoCar)
	require.NoError(t, err, "the signed commit verifies against the did document key")
	assert.Equal(t, did, commit.DID)
	assert.Equal(t, latest.Rev, commit.Rev)

	_, full, err := repo.LoadRepoFromCAR(ctx, bytes.NewReader(repoCar))
	require.NoError(t, err, "the whole tree loads from the getRepo car")
	nsid, err := syntax.ParseNSID(collection)
	require.NoError(t, err)
	recordKey, err := syntax.ParseRecordKey(rkey)
	require.NoError(t, err)
	recordCID, err := full.GetRecordCID(ctx, nsid, recordKey)
	require.NoError(t, err, "the invite's inclusion proof walks the mst under the signed commit")
	require.NotNil(t, recordCID)

	proofCar, err := comatproto.SyncGetRecord(ctx, xc, collection, did, rkey)
	require.NoError(t, err, "sync.getRecord answers an unmodified client")
	proofCommit, _, err := repo.LoadCommitFromCAR(ctx, bytes.NewReader(proofCar))
	require.NoError(t, err, "the proof car roots at the signed commit")
	assert.Equal(t, commit.Data.String(), proofCommit.Data.String())
	assert.Equal(t, commit.Sig, proofCommit.Sig, "the same commit rides both cars")
	_, proofRepo, err := repo.LoadRepoFromCAR(ctx, bytes.NewReader(proofCar))
	require.NoError(t, err, "the inclusion proof carries the blocks the walk needs")
	proofCID, err := proofRepo.GetRecordCID(ctx, nsid, recordKey)
	require.NoError(t, err)
	assert.Equal(t, recordCID.String(), proofCID.String())

	blocksCar, err := comatproto.SyncGetBlocks(ctx, xc, []string{commit.Data.String()}, did)
	require.NoError(t, err, "sync.getBlocks answers an unmodified client")
	_, blocksRepo, err := repo.LoadRepoFromCAR(ctx, bytes.NewReader(blocksCar))
	require.NoError(t, err, "the mst root arrives by name")
	namedCID, err := blocksRepo.GetRecordCID(ctx, nsid, recordKey)
	require.NoError(t, err)
	assert.Equal(t, recordCID.String(), namedCID.String())

	listed, err := comatproto.SyncListRepos(ctx, xc, "", 100)
	require.NoError(t, err, "sync.listRepos answers an unmodified client")
	assert.True(t, lo.ContainsBy(listed.Repos, func(row *comatproto.SyncListRepos_Repo) bool {
		return row.Did == did
	}))

	records, err := comatproto.RepoListRecords(ctx, xc, collection, "", 50, did, false)
	require.NoError(t, err, "repo.listRecords answers an unmodified client")
	assert.Equal(t, "at://"+did+"/"+collection+"/"+rkey, records.Records[0].Uri)
	invite, ok := records.Records[0].Value.Val.(*tangled.KnotMemberInvite)
	require.True(t, ok, "the value decodes as the generated lexicon type")
	assert.Equal(t, "1970-01-01T00:16:40Z", invite.CreatedAt)

	raw, _, err := full.GetRecordBytes(ctx, nsid, recordKey)
	require.NoError(t, err, "the stored record bytes come back out of the signed tree")
	var stored MemberInvite
	require.NoError(t, stored.UnmarshalCBOR(bytes.NewReader(raw)))
	assert.Equal(t, "did:web:olaren.dev", stored.Editor, "the knot serves the undeclared editor field")
	assert.Equal(t, "1970-01-01T00:16:40Z", stored.CreatedAt)

	describe, err := comatproto.RepoDescribeRepo(ctx, xc, did)
	require.NoError(t, err, "repo.describeRepo answers an unmodified client")
	assert.Equal(t, did, describe.Did)
	assert.Contains(t, lo.Map(describe.Collections, func(row string, _ int) string { return row }), collection)

	status, err := comatproto.SyncGetRepoStatus(ctx, xc, did)
	require.NoError(t, err, "sync.getRepoStatus answers an unmodified client")
	require.NotNil(t, status.Rev)
	assert.Equal(t, latest.Rev, *status.Rev)

	resolved, err := comatproto.IdentityResolveHandle(ctx, xc, os.Getenv("KNOT_TEST_HANDLE"))
	require.NoError(t, err, "identity.resolveHandle answers an unmodified client")
	assert.Equal(t, did, resolved.Did)
}
