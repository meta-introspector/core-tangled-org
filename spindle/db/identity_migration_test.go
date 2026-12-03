package db

import (
	"context"
	"database/sql"
	"encoding/json"
	"os"
	"path/filepath"
	"slices"
	"testing"

	"tangled.org/core/spindle/models"
	"tangled.org/core/workflow"
)

func TestPipelineIdentityFinalSchemaHasNoLegacyState(t *testing.T) {
	ctx := context.Background()
	database, err := Make(ctx, filepath.Join(t.TempDir(), "final-schema.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer database.Close()
	if err := database.MigratePipelineLogFiles(""); err != nil {
		t.Fatal(err)
	}

	for _, table := range []string{"events", "events_legacy", "pipeline_log_renames", "feed_cursors", "feed_refs"} {
		var count int
		if err := database.QueryRow(`select count(*) from sqlite_master where type = 'table' and name = ?`, table).Scan(&count); err != nil || count != 0 {
			t.Fatalf("legacy table %s count = %d, %v", table, count, err)
		}
	}
	legacyColumns := map[string][]string{
		"pipelines":                  {"knot", "rkey", "definitions"},
		"workflow_statuses":          {"rkey"},
		"jobs":                       {"pipeline_id_knot", "pipeline_id_rkey"},
		"mill_leases":                {"knot", "rkey"},
		"mill_artifacts":             {"knot", "rkey"},
		"executor_pending_artifacts": {"knot", "rkey"},
	}
	for table, columns := range legacyColumns {
		for _, column := range columns {
			var count int
			if err := database.QueryRow(`select count(*) from pragma_table_info(?) where name = ?`, table, column).Scan(&count); err != nil || count != 0 {
				t.Fatalf("legacy column %s.%s count = %d, %v", table, column, count, err)
			}
		}
	}
}

func TestPipelineMigrationSkipsMalformedLegacyRows(t *testing.T) {
	ctx := context.Background()
	dbPath := filepath.Join(t.TempDir(), "malformed.db")
	database, err := Make(ctx, dbPath)
	if err != nil {
		t.Fatal(err)
	}
	if err := database.Close(); err != nil {
		t.Fatal(err)
	}

	rawDB, err := sql.Open("sqlite3", dbPath)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := rawDB.Exec(`
		delete from migrations where name in ('pipelines-and-workflow-statuses', 'pipeline-id-identity', 'drop-legacy-pipeline-events', 'private-pipeline-runs');

		alter table jobs rename column pipeline_id to pipeline_id_rkey;
		alter table jobs add column pipeline_id_knot text not null default '';

		alter table mill_leases rename column pipeline_id to rkey;
		alter table mill_leases add column knot text not null default '';

		drop index idx_mill_artifacts_workflow_identity;
		alter table mill_artifacts rename column pipeline_id to rkey;
		alter table mill_artifacts add column knot text not null default '';
		create index idx_mill_artifacts_workflow_identity on mill_artifacts(knot, rkey, workflow, id desc);

		alter table executor_pending_artifacts rename column pipeline_id to rkey;
		alter table executor_pending_artifacts add column knot text not null default '';

		drop table pipeline_log_renames;
		drop table if exists events_legacy;
		drop table pipelines;
		drop table workflow_statuses;
		create table events (
			rkey text not null,
			nsid text not null,
			event text not null,
			created integer not null
		);
		insert into events (rkey, nsid, event, created) values ('3mu2xwiorc2xl', 'sh.tangled.pipeline', '{', 1);
	`); err != nil {
		rawDB.Close()
		t.Fatal(err)
	}
	repo := "did:plc:validrepo"
	if _, err := rawDB.Exec(`insert into private_repos (repo_did) values (?)`, repo); err != nil {
		t.Fatal(err)
	}
	validPipeline := workflow.PipelineSpec{
		TriggerMetadata: &workflow.TriggerMetadata{
			Kind: "push",
			Repo: &workflow.TriggerRepo{Knot: "knot.test", RepoDid: &repo},
			Push: &workflow.PushTriggerData{NewSha: "1111111111111111111111111111111111111111", Ref: "refs/heads/main"},
		},
		Workflows: []*workflow.WorkflowSpec{{Name: "ci.yml", Raw: "when:\n  - event: push\n"}},
	}
	validJSON, err := json.Marshal(validPipeline)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := rawDB.Exec(`insert into events (rkey, nsid, event, created) values (?, ?, ?, ?)`, "3mu2xwiorc2xm", legacyPipelineNSID, validJSON, int64(2)); err != nil {
		t.Fatal(err)
	}
	statusJSON, err := json.Marshal(legacyPipelineStatus{
		Pipeline: "at://did:plc:validrepo/sh.tangled.pipeline/3mu2xwiorc2xm",
		Workflow: "ci.yml", Status: "success", CreatedAt: "2026-08-31T08:00:00Z",
	})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := rawDB.Exec(`insert into events (rkey, nsid, event, created) values (?, ?, ?, ?)`, "status-valid", legacyPipelineStatusNSID, statusJSON, int64(3)); err != nil {
		t.Fatal(err)
	}
	if _, err := rawDB.Exec(`insert into events (rkey, nsid, event, created) values (?, ?, ?, ?)`, "status-broken", legacyPipelineStatusNSID, "{", int64(4)); err != nil {
		t.Fatal(err)
	}
	invalidDefinitionPipeline := validPipeline
	invalidDefinitionPipeline.Workflows = []*workflow.WorkflowSpec{
		{Name: "valid.yml", Raw: "when:\n  - event: push\n"},
		{Name: "broken.yml", Raw: "when: ["},
	}
	invalidDefinitionJSON, err := json.Marshal(invalidDefinitionPipeline)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := rawDB.Exec(`insert into events (rkey, nsid, event, created) values (?, ?, ?, ?)`, "3mu2xwiorc2xn", legacyPipelineNSID, invalidDefinitionJSON, int64(5)); err != nil {
		t.Fatal(err)
	}

	orphanStatusJSON, err := json.Marshal(legacyPipelineStatus{
		Pipeline: "at://did:plc:validrepo/sh.tangled.pipeline/3mu2xwiorc2xn",
		Workflow: "broken.yml", Status: "failed", CreatedAt: "2026-08-31T08:01:00Z",
	})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := rawDB.Exec(`insert into events (rkey, nsid, event, created) values (?, ?, ?, ?)`, "status-orphan", legacyPipelineStatusNSID, orphanStatusJSON, int64(6)); err != nil {
		t.Fatal(err)
	}
	if err := rawDB.Close(); err != nil {
		t.Fatal(err)
	}
	logDir := filepath.Join(t.TempDir(), "logs")
	if err := os.MkdirAll(logDir, 0o755); err != nil {
		t.Fatal(err)
	}
	pipelineID := models.PipelineId("3mu2xwiorc2xm")
	oldLog := models.LegacyLogFilePath(logDir, "knot.test", pipelineID, "ci.yml")
	if err := os.WriteFile(oldLog, []byte("historical log"), 0o644); err != nil {
		t.Fatal(err)
	}

	upgraded, err := Make(ctx, dbPath)
	if err != nil {
		t.Fatal(err)
	}
	defer upgraded.Close()
	if err := upgraded.MigratePipelineLogFiles(logDir); err != nil {
		t.Fatal(err)
	}
	var archivedEventsTable int
	if err := upgraded.QueryRow(`select count(*) from sqlite_master where type = 'table' and name = 'events_legacy'`).Scan(&archivedEventsTable); err != nil || archivedEventsTable != 0 {
		t.Fatalf("events_legacy table count = %d, %v", archivedEventsTable, err)
	}
	var converted int
	if err := upgraded.QueryRow(`select count(*) from pipelines`).Scan(&converted); err != nil {
		t.Fatal(err)
	}
	if converted != 1 {
		t.Fatalf("valid legacy pipelines converted = %d", converted)
	}

	var statuses int
	if err := upgraded.QueryRow(`select count(*) from workflow_statuses`).Scan(&statuses); err != nil || statuses != 1 {
		t.Fatalf("workflow statuses = %d, %v", statuses, err)
	}
	record, err := upgraded.GetPipeline(ctx, pipelineID)
	if err != nil {
		t.Fatal(err)
	}
	if !record.PrivateRun {
		t.Fatal("a legacy run of a currently private repo wasn't marked private")
	}
	if len(record.Workflows) != 1 || record.Workflows[0].Definition == nil {
		t.Fatalf("canonical workflow = %#v", record.Workflows)
	}
	workflow := record.Workflows[0]
	definition := workflow.Definition
	if definition.Hash != nil || !slices.Equal(definition.Triggers, []string{"org.tangled.event.push"}) {
		t.Fatalf("canonical definition = %#v", definition)
	}
	file := definition.Source.File
	if file == nil || file.Repo != repo || file.Commit != record.Commit || file.Path != ".tangled/workflows/ci.yml" {
		t.Fatalf("canonical source = %#v", file)
	}
	if record.ID != pipelineID || record.Trigger.Push == nil || record.Trigger.Push.Ref != "refs/heads/main" || workflow.Status != "success" || workflow.FinishedAt == nil {
		t.Fatalf("canonical run = %#v", record)
	}
	if err := upgraded.MigrateRepoLogFiles(logDir); err != nil {
		t.Fatal(err)
	}
	wid := models.WorkflowId{PipelineId: pipelineID, Name: "ci.yml"}
	newLog := models.LogFilePath(logDir, string(repo), wid)
	if info, err := os.Stat(newLog); err != nil || info.Mode().Perm() != 0o600 {
		t.Fatalf("log mode after migration: %v, %v", info, err)
	}
	if _, err := os.Stat(flatLogPath(logDir, wid)); !os.IsNotExist(err) {
		t.Fatalf("flat log path remains after migration: %v", err)
	}
	if contents, err := os.ReadFile(newLog); err != nil || string(contents) != "historical log" {
		t.Fatalf("migrated log = %q, %v", contents, err)
	}
	if _, err := upgraded.GetPipeline(ctx, models.PipelineId("3mu2xwiorc2xn")); err != sql.ErrNoRows {
		t.Fatalf("pipeline with malformed definition survived migration: %v", err)
	}
}

func TestMigratePipelineLogFilesDoesNotClobberAndResumesHardLink(t *testing.T) {
	ctx := context.Background()
	database, err := Make(ctx, filepath.Join(t.TempDir(), "logs.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer database.Close()
	pipelineID := models.PipelineId("3mu2xwiorc2xl")
	if _, err := database.Exec(`insert into pipeline_log_renames (knot, pipeline_id, workflow) values (?, ?, ?)`, "knot.test", pipelineID, "ci.yml"); err != nil {
		t.Fatal(err)
	}
	logDir := filepath.Join(t.TempDir(), "logs")
	if err := os.MkdirAll(logDir, 0o755); err != nil {
		t.Fatal(err)
	}
	oldPath := models.LegacyLogFilePath(logDir, "knot.test", pipelineID, "ci.yml")
	newPath := flatLogPath(logDir, models.WorkflowId{PipelineId: pipelineID, Name: "ci.yml"})
	if err := os.WriteFile(oldPath, []byte("old"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(newPath, []byte("new"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := database.MigratePipelineLogFiles(logDir); err == nil {
		t.Fatal("expected existing destination to reject migration")
	}
	if oldData, _ := os.ReadFile(oldPath); string(oldData) != "old" {
		t.Fatalf("old path changed: %q", oldData)
	}
	if newData, _ := os.ReadFile(newPath); string(newData) != "new" {
		t.Fatalf("new path changed: %q", newData)
	}

	if err := os.Remove(newPath); err != nil {
		t.Fatal(err)
	}
	if err := os.Link(oldPath, newPath); err != nil {
		t.Fatal(err)
	}
	if err := database.MigratePipelineLogFiles(logDir); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(oldPath); !os.IsNotExist(err) {
		t.Fatalf("old hard link still exists: %v", err)
	}
	if data, err := os.ReadFile(newPath); err != nil || string(data) != "old" {
		t.Fatalf("new hard link = %q, %v", data, err)
	}
	var renameTable int
	if err := database.QueryRow(`select count(*) from sqlite_master where type = 'table' and name = 'pipeline_log_renames'`).Scan(&renameTable); err != nil || renameTable != 0 {
		t.Fatalf("pipeline_log_renames table count = %d, %v", renameTable, err)
	}
	if err := database.MigratePipelineLogFiles(logDir); err != nil {
		t.Fatalf("repeat log migration: %v", err)
	}
}
