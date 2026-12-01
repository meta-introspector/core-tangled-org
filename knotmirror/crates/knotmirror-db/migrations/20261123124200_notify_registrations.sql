CREATE TABLE notify_registrations (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    did TEXT NOT NULL,
    endpoint TEXT NOT NULL,
    token_hash BYTEA NOT NULL,
    failed_since_us BIGINT,
    UNIQUE (did, endpoint)
);
