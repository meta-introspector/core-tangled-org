-- urls stay keyed by did so a handle change never moves one, and rendering swaps the handle in
ALTER TABLE urls ADD COLUMN did TEXT;

-- the owner did is the one path segment that starts with did:
UPDATE urls SET did = substr(url, instr(url, '/did:') + 1) WHERE instr(url, '/did:') > 0;
UPDATE urls SET did = substr(did, 1, instr(did, '/') - 1) WHERE instr(did, '/') > 0;

CREATE INDEX urls_by_did ON urls (did);

-- hydrant's handle for each repo, null when the did doc names none. stale means an
-- identity event came in since, so it gets read again
CREATE TABLE handles (
  did TEXT PRIMARY KEY,
  handle TEXT,
  stale INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
