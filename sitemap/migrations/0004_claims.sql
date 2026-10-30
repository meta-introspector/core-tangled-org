-- a repo's url shows only while the owner's declaration at claim points back at it, like bobbin checks
ALTER TABLE urls ADD COLUMN claim TEXT;

CREATE INDEX urls_by_claim ON urls (claim);

CREATE TABLE declarations (
  uri TEXT PRIMARY KEY,
  repo TEXT NOT NULL
) WITHOUT ROWID;
