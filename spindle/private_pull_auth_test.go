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
	manifest := manifestRecord(testOwner, "repo", s.cfg.Server.Did().String())
	private := "private"
	manifest.Visibility = &private
	e.knot.put(testRepoDid, org_tangled.RepoManifestNSID, "self", manifest)
	declareRunFixture(t, s, testOwner)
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
		result, err := s.db.Exec(`insert into pull_events
			(repo_did,ticket,event,author,sender,pull,rounds,head,source_repo,source_branch,patch,pipeline_id,due)
			values (?, ?, ?, ?, ?, '{}', 1, ?, ?, ?, '', ?, 0)`, ev.RepoDid, ev.Ticket, ev.Event, ev.Author, ev.Sender, ev.Head.Sha, ev.Head.SourceRepo, ev.Head.SourceBranch, ev.Pipeline)
		if err != nil {
			t.Fatal(err)
		}
		ev.ID, err = result.LastInsertId()
		if err != nil {
			t.Fatal(err)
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
