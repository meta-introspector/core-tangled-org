CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

--- phase 1

CREATE TABLE IF NOT EXISTS records (
    seq         INTEGER NOT NULL,
    sh_did      TEXT NOT NULL,
    sh_nsid     TEXT NOT NULL,
    sh_rkey     TEXT NOT NULL,
    -- for depends_on and deletes, which address a record by its uri
    sh_uri      TEXT GENERATED ALWAYS AS ('at://' || sh_did || '/' || sh_nsid || '/' || sh_rkey) VIRTUAL,
    sh_cid      TEXT,
    sh_record   TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    -- pending | migrated | noop | blocklisted | unauthorized | deleted | malformed
    -- | skipped | failed, see `store::State`
    state       TEXT NOT NULL,
    retry_count INTEGER NOT NULL,
    retry_after INTEGER NOT NULL,
    note        TEXT,
    -- the org record references to this one resolve to
    org_uri     TEXT,
    PRIMARY KEY (sh_did, sh_nsid, sh_rkey) -- a generated column may not be one
);

CREATE TABLE IF NOT EXISTS depends_on (
    source_sh_uri text not null,
    target_sh_uri text not null,
    FOREIGN KEY (source_sh_uri) REFERENCES records(sh_uri) ON DELETE CASCADE
);

-- one row per `sh.tangled.repo` record, not per repo did: renames leave several records
-- claiming one did
CREATE TABLE IF NOT EXISTS repo_aliases (
    sh_did   TEXT NOT NULL,
    sh_rkey  TEXT NOT NULL,
    sh_uri   TEXT GENERATED ALWAYS AS ('at://' || sh_did || '/sh.tangled.repo/' || sh_rkey) VIRTUAL,
    repo_did TEXT NOT NULL,
    PRIMARY KEY (sh_did, sh_rkey) -- a generated column may not be one
);

-- `org.tangled.track.ticket` rkeys number per repo from 1
CREATE TABLE IF NOT EXISTS repos (
    did            TEXT PRIMARY KEY,
    next_ticket_id INTEGER NOT NULL DEFAULT 1
);

--- phase 2

-- one row per org record, except tickets: every issue, pull and action appends a version,
-- and the latest one is the ticket
CREATE TABLE IF NOT EXISTS migrated (
    id         INTEGER PRIMARY KEY,
    sh_uri     TEXT NOT NULL,
    org_uri    TEXT NOT NULL,
    org_cid    TEXT NOT NULL,
    org_record TEXT NOT NULL,
    seeded     INTEGER NOT NULL DEFAULT 0
);

--- phase 3

-- one row per authority of a `migrated.org_uri`, which is often not the sh record's author
CREATE TABLE IF NOT EXISTS accounts (
    did         TEXT PRIMARY KEY,
    -- user | repo. repo accounts go to the foster knot
    kind        TEXT NOT NULL,
    -- pending | seeding | done | failed. a `done` account with new work goes back to `pending`
    state       TEXT NOT NULL,
    retry_count INTEGER NOT NULL DEFAULT 0,
    retry_after INTEGER NOT NULL DEFAULT 0,
    note        TEXT
);

-- org record versions not seeded yet whose sh record still exists: a ticket exists while its
-- first version's issue or pull does. One view, so the queries deciding which accounts have
-- work and the one reading it out agree.
CREATE VIEW IF NOT EXISTS seedable AS
SELECT m.id, m.org_uri, m.org_cid, m.org_record
FROM migrated m
JOIN migrated o ON o.id = (SELECT min(id) FROM migrated WHERE org_uri = m.org_uri)
JOIN records r ON r.sh_uri = o.sh_uri
WHERE m.seeded = 0 AND r.state <> 'deleted';

-- blobs the owner's host cannot serve otherwise: ones phase 2 made, and ones owned by an
-- account other than the uploader. The liar PDS's getBlob falls back to the uploader's PDS.
CREATE TABLE IF NOT EXISTS blobs (
    did       TEXT NOT NULL,
    cid       TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size      INTEGER NOT NULL,
    source    TEXT, -- uploader, NULL when phase 2 made it
    bytes     BLOB, -- NULL until fetched from `source`
    seeded    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (did, cid)
);

-- a `<= now` predicate can't live in a partial index
CREATE INDEX IF NOT EXISTS records_queue ON records(created_at) WHERE state = 'pending';
-- depends_on's FK needs a unique index on its parent key
CREATE UNIQUE INDEX IF NOT EXISTS records_sh_uri ON records(sh_uri);
CREATE INDEX IF NOT EXISTS depends_on_source ON depends_on(source_sh_uri);
CREATE INDEX IF NOT EXISTS depends_on_target ON depends_on(target_sh_uri);
CREATE INDEX IF NOT EXISTS migrated_sh_uri ON migrated(sh_uri);
CREATE INDEX IF NOT EXISTS migrated_versions ON migrated(org_uri, id);
-- on org_uri: phase 3 scans a did-prefix range of it
CREATE INDEX IF NOT EXISTS migrated_unseeded ON migrated(org_uri) WHERE seeded = 0;
CREATE UNIQUE INDEX IF NOT EXISTS repo_aliases_sh_uri ON repo_aliases(sh_uri);
CREATE INDEX IF NOT EXISTS repo_aliases_repo_did ON repo_aliases(repo_did);
