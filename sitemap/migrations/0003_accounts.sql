-- the account holding a url's record, which for a repo is the repo's own did
ALTER TABLE urls ADD COLUMN record_did TEXT;

CREATE INDEX urls_by_record_did ON urls (record_did);

-- accounts last seen deleted, deactivated or taken down. their urls stay so a reactivation brings them back
CREATE TABLE inactive (
  did TEXT PRIMARY KEY,
  status TEXT
) WITHOUT ROWID;
