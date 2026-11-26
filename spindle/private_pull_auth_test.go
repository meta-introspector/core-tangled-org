package spindle

import (
	"context"
	"testing"

	"github.com/bluesky-social/indigo/atproto/syntax"
	"tangled.org/core/api/org_tangled"
	"tangled.org/core/spindle/db"
	"tangled.org/core/spindle/models"
)

func TestPrivatePullAutoApprovalFollowsTheKnot(t *testing.T) {
	e := newPRPipelineEnv(t)
	s := e.n.s
	if err := s.db.SetRepoPrivate(testRepoDid, true); err != nil {
		t.Fatal(err)
	}
	e.knot.erase(testRepoDid, org_tangled.GraphCollaboratorNSID, testBob.String())
	e.knot.put(testRepoDid, org_tangled.GraphCollaboratorNSID, testCarol.String(), map[string]string{"createdAt": "2026-01-01T00:00:00Z"})
	repo, err := s.servedRepo(testRepoDid)
	if err != nil || repo == nil {
		t.Fatalf("served repo = %v, %v", repo, err)
	}
	ctx := context.Background()
	sha := e.head(t)
	for _, tc := range []struct {
		id             models.PipelineId
		author, sender syntax.DID
		blocked        bool
	}{
		{"removed-author", testBob, testOwner, true},
		{"removed-sender", testCarol, testBob, true},
		{"added-author", testCarol, testCarol, false},
	} {
		ev := db.PullEvent{
			RepoDid: testRepoDid, Ticket: pullRkey, Event: models.WebhookEventPullRequestCreated,
			Author: tc.author, Sender: tc.sender, Pipeline: tc.id,
			Head: db.PullHead{Sha: sha, SourceRepo: testRepoDid.String(), SourceBranch: "topic"},
		}
		if err := s.triggerPullPipeline(ctx, repo, ev, "main"); err != nil {
			t.Fatal(err)
		}
		record, err := s.db.GetPipeline(ctx, tc.id)
		if err != nil {
			t.Fatal(err)
		}
		t.Run(tc.id.String(), func(t *testing.T) { wantBlocked(t, e.n, record, tc.blocked) })
	}
}
