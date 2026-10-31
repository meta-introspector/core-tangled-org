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
	"testing"
	"time"

	comatproto "github.com/bluesky-social/indigo/api/atproto"
	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/repo"
	"github.com/bluesky-social/indigo/atproto/syntax"
	indigoxrpc "github.com/bluesky-social/indigo/xrpc"
	"github.com/ipfs/go-cid"
	"github.com/samber/lo"
	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"
	cbg "github.com/whyrusleeping/cbor-gen"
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

func knotClient(t *testing.T) *indigoxrpc.Client {
	t.Helper()
	return &indigoxrpc.Client{
		Host:   os.Getenv("KNOT_TEST_BASE_URL"),
		Client: &http.Client{Timeout: 10 * time.Second},
	}
}

func directory(t *testing.T, didEnv string) identity.Directory {
	t.Helper()
	did, err := syntax.ParseDID(os.Getenv(didEnv))
	require.NoError(t, err, "%s must be a did", didEnv)
	resp, err := http.Get(os.Getenv("KNOT_TEST_BASE_URL") + "/.well-known/did.json")
	require.NoError(t, err, "did.json must be reachable over http")
	defer resp.Body.Close()
	require.Equal(t, http.StatusOK, resp.StatusCode, "did.json fetch must return 200")
	var doc identity.DIDDocument
	require.NoError(t, json.NewDecoder(resp.Body).Decode(&doc), "did.json must parse as a did document")
	require.Equal(t, did, doc.DID, "served did.json must match the knot did")
	dir := identity.NewMockDirectory()
	dir.Insert(identity.ParseIdentity(&doc))
	return dir
}

func provenRecord(t *testing.T, ctx context.Context, xc *indigoxrpc.Client, dir identity.Directory, did syntax.DID, collection syntax.NSID, rkey syntax.RecordKey) (*repo.Commit, *repo.Repo, cid.Cid) {
	t.Helper()
	repoCar, err := comatproto.SyncGetRepo(ctx, xc, did.String(), "")
	require.NoError(t, err, "sync.getRepo must succeed for an unmodified client, did %s", did)

	commit, err := repo.VerifyCommitSignatureFromCar(ctx, dir, repoCar)
	require.NoError(t, err, "the signed commit verifies against the did document key")
	assert.Equal(t, did.String(), commit.DID)

	_, full, err := repo.LoadRepoFromCAR(ctx, bytes.NewReader(repoCar))
	require.NoError(t, err, "the whole tree loads from the getRepo car")
	recordCID, err := full.GetRecordCID(ctx, collection, rkey)
	require.NoError(t, err, "the record's inclusion proof verifies the record against the mst under the signed commit")
	require.NotNil(t, recordCID)

	proofCar, err := comatproto.SyncGetRecord(ctx, xc, collection.String(), did.String(), rkey.String())
	require.NoError(t, err, "sync.getRecord must succeed for an unmodified client")
	proofCommit, _, err := repo.LoadCommitFromCAR(ctx, bytes.NewReader(proofCar))
	require.NoError(t, err, "the proof car roots at the signed commit")
	assert.Equal(t, commit.Data.String(), proofCommit.Data.String())
	assert.Equal(t, commit.Sig, proofCommit.Sig, "the same commit rides both cars")
	_, proofRepo, err := repo.LoadRepoFromCAR(ctx, bytes.NewReader(proofCar))
	require.NoError(t, err, "the inclusion proof has the blocks the walk needs")
	proofCID, err := proofRepo.GetRecordCID(ctx, collection, rkey)
	require.NoError(t, err)
	assert.Equal(t, recordCID.String(), proofCID.String())
	return commit, full, *recordCID
}

func TestKnotServesComAtprotoReads(t *testing.T) {
	ctx := context.Background()
	xc := knotClient(t)
	did, err := syntax.ParseDID(os.Getenv("KNOT_TEST_DID"))
	require.NoError(t, err, "KNOT_TEST_DID must be a did")
	collection, err := syntax.ParseNSID(os.Getenv("KNOT_TEST_COLLECTION"))
	require.NoError(t, err, "KNOT_TEST_COLLECTION must be an nsid")
	rkey, err := syntax.ParseRecordKey(os.Getenv("KNOT_TEST_RKEY"))
	require.NoError(t, err, "KNOT_TEST_RKEY must be a record key")

	latest, err := comatproto.SyncGetLatestCommit(ctx, xc, did.String())
	require.NoError(t, err, "sync.getLatestCommit must return a commit for an unmodified client")
	assert.NotEmpty(t, latest.Rev)

	dir := directory(t, "KNOT_TEST_DID")
	commit, full, recordCID := provenRecord(t, ctx, xc, dir, did, collection, rkey)
	assert.Equal(t, latest.Rev, commit.Rev)

	blocksCar, err := comatproto.SyncGetBlocks(ctx, xc, []string{commit.Data.String()}, did.String())
	require.NoError(t, err, "sync.getBlocks must succeed for an unmodified client")
	_, blocksRepo, err := repo.LoadRepoFromCAR(ctx, bytes.NewReader(blocksCar))
	require.NoError(t, err, "the mst root arrives by name")
	blockCID, err := blocksRepo.GetRecordCID(ctx, collection, rkey)
	require.NoError(t, err)
	assert.Equal(t, recordCID.String(), blockCID.String())

	listed, err := comatproto.SyncListRepos(ctx, xc, "", 100)
	require.NoError(t, err, "sync.listRepos must succeed for an unmodified client")
	assert.True(t, lo.ContainsBy(listed.Repos, func(row *comatproto.SyncListRepos_Repo) bool {
		return row.Did == did.String()
	}))

	var records struct {
		Records []struct {
			Uri   string `json:"uri"`
			Value struct {
				CreatedAt string `json:"createdAt"`
			} `json:"value"`
		} `json:"records"`
	}
	err = xc.LexDo(ctx, indigoxrpc.Query, "", "com.atproto.repo.listRecords", map[string]any{
		"repo":       did.String(),
		"collection": collection.String(),
		"limit":      50,
	}, nil, &records)
	require.NoError(t, err, "repo.listRecords must succeed for an unmodified client")
	require.NotEmpty(t, records.Records)
	assert.Equal(t, "at://"+did.String()+"/"+collection.String()+"/"+rkey.String(), records.Records[0].Uri)
	assert.Equal(t, "1970-01-01T00:18:20Z", records.Records[0].Value.CreatedAt)

	raw, _, err := full.GetRecordBytes(ctx, collection, rkey)
	require.NoError(t, err, "the stored record bytes come back out of the signed tree")
	stored := stringFields{}
	require.NoError(t, stored.UnmarshalCBOR(bytes.NewReader(raw)))
	assert.Equal(t, "did:web:olaren.dev", stored["x-tngl-editor"], "the knot must serve the undeclared editor field")
	assert.Equal(t, "1970-01-01T00:18:20Z", stored["createdAt"])

	describe, err := comatproto.RepoDescribeRepo(ctx, xc, did.String())
	require.NoError(t, err, "repo.describeRepo must succeed for an unmodified client")
	assert.Equal(t, did.String(), describe.Did)
	assert.Contains(t, lo.Map(describe.Collections, func(row string, _ int) string { return row }), collection.String())

	status, err := comatproto.SyncGetRepoStatus(ctx, xc, did.String())
	require.NoError(t, err, "sync.getRepoStatus must succeed for an unmodified client")
	require.NotNil(t, status.Rev)
	assert.Equal(t, latest.Rev, *status.Rev)

	resolved, err := comatproto.IdentityResolveHandle(ctx, xc, os.Getenv("KNOT_TEST_HANDLE"))
	require.NoError(t, err, "identity.resolveHandle must succeed for an unmodified client")
	assert.Equal(t, did.String(), resolved.Did)
}
