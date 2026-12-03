package db

import (
	"context"
	"database/sql"
	"path/filepath"
	"testing"

	"tangled.org/core/spindle/models"
)

func TestMakeAcceptsPrebackfilledArtifactIdentity(t *testing.T) {
	path := filepath.Join(t.TempDir(), "spindle.db")
	legacy, err := sql.Open("sqlite3", path)
	if err != nil {
		t.Fatalf("open legacy database: %v", err)
	}
	if _, err := legacy.Exec(`
		create table mill_artifacts (
			id       integer primary key autoincrement,
			lease_id text not null,
			repo_did text not null,
			knot     text not null default '',
			rkey     text not null default '',
			workflow text not null,
			ref      text not null,
			hash     text not null
		);
		insert into mill_artifacts (
			id, lease_id, repo_did, knot, rkey, workflow, ref, hash
		) values (
			1, 'legacy-lease', 'did:plc:legacy-repo', 'knot', 'rkey',
			'build.yml', 'legacy-ref', 'legacy-hash'
		);
	`); err != nil {
		legacy.Close()
		t.Fatalf("seed legacy database: %v", err)
	}
	if err := legacy.Close(); err != nil {
		t.Fatalf("close legacy database: %v", err)
	}

	d, err := Make(context.Background(), path)
	if err != nil {
		t.Fatalf("Make: %v", err)
	}
	t.Cleanup(func() { d.Close() })

	wid := models.WorkflowId{PipelineId: models.PipelineId("rkey"), Name: "build.yml"}
	if err := d.CreatePipeline(&models.PipelineRecord{ID: wid.PipelineId, RepoDID: "did:plc:legacy-repo"}); err != nil {
		t.Fatal(err)
	}
	log, err := d.GetFinishedLog("did:plc:legacy-repo", wid)
	if err != nil || log.Ref != "legacy-ref" {
		t.Fatalf("legacy artifact for owner = %+v, %v", log, err)
	}

	newWID := models.WorkflowId{PipelineId: models.PipelineId("new-rkey"), Name: "build.yml"}
	if err := d.SaveArtifactRef("new-lease", "did:plc:repo", newWID, "new-ref", "new-hash"); err != nil {
		t.Fatalf("SaveArtifactRef: %v", err)
	}
}

func TestMakeMigratesLegacyMillArtifactsRepoDID(t *testing.T) {
	path := filepath.Join(t.TempDir(), "spindle.db")
	legacy, err := sql.Open("sqlite3", path)
	if err != nil {
		t.Fatalf("open legacy database: %v", err)
	}
	if _, err := legacy.Exec(`
		create table mill_artifacts (
			id       integer primary key autoincrement,
			lease_id text not null,
			knot     text not null,
			rkey     text not null,
			workflow text not null,
			ref      text not null,
			hash     text not null
		);
		create table mill_leases (
			lease_id text primary key,
			node_id  text not null,
			epoch    text not null,
			engine   text not null,
			knot     text not null,
			rkey     text not null,
			workflow text not null,
			state    text not null,
			repo_did text
		);
		insert into mill_leases (
			lease_id, node_id, epoch, engine, knot, rkey, workflow, state, repo_did
		) values (
			'legacy-lease', 'node', 'epoch', 'engine', 'knot', 'rkey',
			'legacy-workflow', 'done', 'did:plc:legacy-repo'
		);
		insert into mill_artifacts (lease_id, knot, rkey, workflow, ref, hash)
		values ('legacy-lease', 'knot', 'rkey', 'legacy-workflow', 'legacy-ref', 'legacy-hash');
	`); err != nil {
		legacy.Close()
		t.Fatalf("seed legacy database: %v", err)
	}
	if err := legacy.Close(); err != nil {
		t.Fatalf("close legacy database: %v", err)
	}

	d, err := Make(context.Background(), path)
	if err != nil {
		t.Fatalf("Make: %v", err)
	}
	t.Cleanup(func() { d.Close() })

	var repoDID string
	if err := d.QueryRow(`select repo_did from mill_artifacts where lease_id = 'legacy-lease'`).Scan(&repoDID); err != nil {
		t.Fatalf("query migrated artifact: %v", err)
	}
	if repoDID != "did:plc:legacy-repo" {
		t.Fatalf("legacy repo_did = %q, want did:plc:legacy-repo", repoDID)
	}
}

func TestOldFinishedLogsFollowThePipelineRepo(t *testing.T) {
	ctx := context.Background()
	path := filepath.Join(t.TempDir(), "spindle.db")
	d, err := Make(ctx, path)
	if err != nil {
		t.Fatal(err)
	}
	const repo = "did:plc:legacy-repo"
	wid := models.WorkflowId{PipelineId: "pipeline-1", Name: "build.yml"}
	if err := d.CreatePipeline(&models.PipelineRecord{ID: wid.PipelineId, RepoDID: repo}); err != nil {
		t.Fatal(err)
	}
	if _, err := d.Exec(`
		delete from migrations where name = 'scope-workflow-logs-by-repo';
		alter table executor_pending_artifacts drop column repo_did;
	`); err != nil {
		t.Fatal(err)
	}
	const ref = "logs/legacy-lease.log"
	if err := d.SaveArtifactRef("legacy-lease", "", wid, ref, "hash"); err != nil {
		t.Fatal(err)
	}
	orphan := models.WorkflowId{PipelineId: "missing-pipeline", Name: wid.Name}
	if err := d.SaveArtifactRef("orphan", "", orphan, "logs/orphan.log", "hash"); err != nil {
		t.Fatal(err)
	}
	if err := d.Close(); err != nil {
		t.Fatal(err)
	}

	for range 2 {
		d, err := Make(ctx, path)
		if err != nil {
			t.Fatal(err)
		}
		log, err := d.GetFinishedLog(repo, wid)
		if err != nil || log.Ref != ref {
			t.Errorf("legacy artifact for owner = %+v, %v", log, err)
		}
		if _, err := d.GetFinishedLog("did:plc:other", wid); err != sql.ErrNoRows {
			t.Errorf("lookup in another repo = %v, want no row", err)
		}
		if _, err := d.GetFinishedLog(repo, orphan); err != sql.ErrNoRows {
			t.Errorf("lookup of artifact with no known repo = %v, want no row", err)
		}
		if _, err := d.GetFinishedLog("", orphan); err != sql.ErrNoRows {
			t.Errorf("lookup without a repo = %v, want no row", err)
		}
		if err := d.Close(); err != nil {
			t.Fatal(err)
		}
	}
}

func TestGetFinishedLogMatchesRepoPipelineAndWorkflow(t *testing.T) {
	d := newTestDB(t)
	wid := models.WorkflowId{PipelineId: models.PipelineId("pipeline-1"), Name: "build.yml"}
	otherPipeline := models.WorkflowId{PipelineId: models.PipelineId("pipeline-2"), Name: wid.Name}
	for _, id := range []models.PipelineId{wid.PipelineId, otherPipeline.PipelineId} {
		if err := d.CreatePipeline(&models.PipelineRecord{ID: id, RepoDID: "did:plc:repo"}); err != nil {
			t.Fatal(err)
		}
	}

	for _, artifact := range []struct {
		leaseID string
		wid     models.WorkflowId
		repoDID string
	}{
		{"wanted-old", wid, "did:plc:repo"},
		{"other-pipeline", otherPipeline, "did:plc:repo"},
		{"wanted-new", wid, "did:plc:repo"},
		{"other-workflow", models.WorkflowId{PipelineId: wid.PipelineId, Name: "test.yml"}, "did:plc:repo"},
	} {
		if err := d.SaveArtifactRef(artifact.leaseID, artifact.repoDID, artifact.wid, models.LogArtifactRef(artifact.repoDID, artifact.leaseID), "hash"); err != nil {
			t.Fatalf("SaveArtifactRef(%s): %v", artifact.leaseID, err)
		}
	}

	log, err := d.GetFinishedLog("did:plc:repo", wid)
	if err != nil {
		t.Fatalf("GetFinishedLog: %v", err)
	}
	if log.LeaseID != "wanted-new" || log.Ref != models.LogArtifactRef("did:plc:repo", "wanted-new") {
		t.Fatalf("GetFinishedLog = %+v, want newest artifact for exact workflow identity", log)
	}
	ref := models.LogArtifactRef("did:plc:other", "other-repo")
	if err := d.SaveArtifactRef("other-repo", "did:plc:repo", wid, ref, "hash"); err != nil {
		t.Fatal(err)
	}
	if _, err := d.GetFinishedLog("did:plc:repo", wid); err == nil {
		t.Fatal("a row for this repo referenced a different repo's object")
	}
}

func TestFinishedLogFollowsPipelineOwnerWhenArtifactRepoDiffers(t *testing.T) {
	d := newTestDB(t)
	const owner = "did:plc:owner"
	const archiveRepo = "did:plc:archive-repo"
	wid := models.WorkflowId{PipelineId: "pipeline-1", Name: "build.yml"}
	if err := d.CreatePipeline(&models.PipelineRecord{ID: wid.PipelineId, RepoDID: owner}); err != nil {
		t.Fatal(err)
	}
	for _, ref := range []string{"logs/lease.log", models.LogArtifactRef(archiveRepo, "lease")} {
		if err := d.SaveArtifactRef("lease", archiveRepo, wid, ref, "hash"); err != nil {
			t.Fatal(err)
		}
		log, err := d.GetFinishedLog(owner, wid)
		if err != nil || log.Ref != ref {
			t.Errorf("finished log for the pipeline owner = %+v, %v", log, err)
		}
		if _, err := d.GetFinishedLog(archiveRepo, wid); err != sql.ErrNoRows {
			t.Errorf("finished log granted to the archive repo: %v", err)
		}
	}
}

func TestFinishedLogRejectsIncompleteWorkflowIdentity(t *testing.T) {
	d := newTestDB(t)
	for _, wid := range []models.WorkflowId{
		{PipelineId: models.PipelineId(""), Name: "build.yml"},
		{PipelineId: models.PipelineId("rkey")},
	} {
		if _, err := d.GetFinishedLog("did:plc:repo", wid); err == nil {
			t.Fatalf("GetFinishedLog(%+v) succeeded", wid)
		}
		if err := d.SaveArtifactRef("lease", "did:plc:repo", wid, "ref", "hash"); err == nil {
			t.Fatalf("SaveArtifactRef(%+v) succeeded", wid)
		}
	}
}
