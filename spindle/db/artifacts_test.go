package db

import (
	"context"
	"database/sql"
	"path/filepath"
	"testing"
)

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
		insert into mill_artifacts (lease_id, workflow, ref, hash)
		values ('legacy-lease', 'legacy-workflow', 'legacy-ref', 'legacy-hash');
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

	var legacyRepoDID string
	if err := d.QueryRow(`select repo_did from mill_artifacts where lease_id = 'legacy-lease'`).Scan(&legacyRepoDID); err != nil {
		t.Fatalf("query migrated artifact: %v", err)
	}
	if legacyRepoDID != "did:plc:legacy-repo" {
		t.Fatalf("legacy repo_did = %q, want did:plc:legacy-repo", legacyRepoDID)
	}

	if err := d.SaveArtifactRef("new-lease", "did:plc:repo", "build", "new-ref", "new-hash"); err != nil {
		t.Fatalf("SaveArtifactRef: %v", err)
	}
	var repoDID string
	if err := d.QueryRow(`select repo_did from mill_artifacts where lease_id = 'new-lease'`).Scan(&repoDID); err != nil {
		t.Fatalf("query new artifact: %v", err)
	}
	if repoDID != "did:plc:repo" {
		t.Fatalf("new repo_did = %q, want did:plc:repo", repoDID)
	}
}
