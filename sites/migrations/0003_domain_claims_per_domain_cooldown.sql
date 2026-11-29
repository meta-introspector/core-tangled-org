-- a released domain keeps its tombstone row for the cooldown, so an account
-- can hold one active claim alongside any number of released ones.
-- sqlite can't drop a column constraint, so the table is rebuilt.
CREATE TABLE domain_claims_new (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  did TEXT NOT NULL,
  domain TEXT NOT NULL UNIQUE,
  deleted TEXT
);
INSERT INTO domain_claims_new (id, did, domain, deleted)
  SELECT id, did, domain, deleted FROM domain_claims;
DROP TABLE domain_claims;
ALTER TABLE domain_claims_new RENAME TO domain_claims;
CREATE UNIQUE INDEX idx_domain_claims_active_did
  ON domain_claims(did) WHERE deleted IS NULL;
