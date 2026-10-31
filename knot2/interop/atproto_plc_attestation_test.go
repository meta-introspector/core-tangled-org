//go:build interop

package interop

import (
	"context"
	"net/http"
	"os"
	"testing"
	"time"

	"github.com/bluesky-social/indigo/atproto/identity"
	"github.com/bluesky-social/indigo/atproto/syntax"
	indigoxrpc "github.com/bluesky-social/indigo/xrpc"
	"github.com/stretchr/testify/assert"
	"github.com/stretchr/testify/require"
)

const attestationCollection = "org.tangled.graph.attestation"
const attestationRkey = "self"

func TestIndigoClientResolvesBobsIssueAndMatchesHisAttestation(t *testing.T) {
	ctx := context.Background()
	xc := knotClient(t)
	did, err := syntax.ParseDID(os.Getenv("KNOT_TEST_REPO_DID"))
	require.NoError(t, err, "KNOT_TEST_REPO_DID must be a did")
	collection, err := syntax.ParseNSID(ticketCollection)
	require.NoError(t, err, "ticket collection must parse as an nsid")
	rkey, err := syntax.ParseRecordKey(os.Getenv("KNOT_TEST_TICKET_RKEY"))
	require.NoError(t, err, "KNOT_TEST_TICKET_RKEY must be a record key")
	editor := os.Getenv("KNOT_TEST_EDITOR")
	bobDID := os.Getenv("KNOT_TEST_BOB_DID")

	dir := &identity.BaseDirectory{
		PLCURL:    os.Getenv("KNOT_TEST_PLC_URL"),
		PLCClient: &http.Client{Timeout: 10 * time.Second},
	}

	_, full, recordCID := provenRecord(t, ctx, xc, dir, did, collection, rkey)

	raw, _, err := full.GetRecordBytes(ctx, collection, rkey)
	require.NoError(t, err, "signed tree must contain the ticket leaf")
	stored, _ := leafFields(t, raw)
	assert.Equal(t, editor, stored["x-tngl-editor"], "block must identify its editor")

	atURI := "at://" + did.String() + "/" + collection.String() + "/" + rkey.String()

	var attestation struct {
		Value struct {
			Subject struct {
				Uri string `json:"uri"`
				Cid string `json:"cid"`
			} `json:"subject"`
		} `json:"value"`
	}
	bob := &indigoxrpc.Client{
		Host:   os.Getenv("KNOT_TEST_PDS_URL"),
		Client: &http.Client{Timeout: 10 * time.Second},
	}
	err = bob.LexDo(ctx, indigoxrpc.Query, "", "com.atproto.repo.getRecord", map[string]any{
		"repo":       bobDID,
		"collection": attestationCollection,
		"rkey":       attestationRkey,
	}, nil, &attestation)
	require.NoError(t, err, "getRecord must return the attestation")
	assert.Equal(t, atURI, attestation.Value.Subject.Uri, "attestation subject must identify the verified ticket")
	assert.Equal(t, recordCID.String(), attestation.Value.Subject.Cid, "attestation strongRef must point at the verified cid")
}
