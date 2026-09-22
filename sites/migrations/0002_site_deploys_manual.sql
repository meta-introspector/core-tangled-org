-- SQLite cannot alter a CHECK constraint, so admitting 'manual' to site_deploys.trigger means
-- rebuilding the table: create it with the new CHECK, copy every row with its id, drop the old
-- table, rename, then restore the index that 0001_init.sql created on it.
CREATE TABLE site_deploys_new (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  repo_did TEXT NOT NULL,
  branch TEXT NOT NULL,
  dir TEXT NOT NULL DEFAULT '/',
  commit_sha TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL CHECK (status IN ('success','failure')),
  trigger TEXT NOT NULL CHECK (trigger IN ('config_change','push','manual')),
  error TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL
);

INSERT INTO site_deploys_new (id, repo_did, branch, dir, commit_sha, status, trigger, error, created_at)
  SELECT id, repo_did, branch, dir, commit_sha, status, trigger, error, created_at FROM site_deploys;

DROP TABLE site_deploys;

ALTER TABLE site_deploys_new RENAME TO site_deploys;

CREATE INDEX IF NOT EXISTS idx_site_deploys_repo_did ON site_deploys(repo_did);
