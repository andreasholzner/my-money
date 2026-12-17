-- Sessions started by the login (US-2), kept in the ledger so they survive
-- the machine stopping when idle. The token itself lives only in the
-- browser's cookie; the ledger holds its SHA-256 hash.
CREATE TABLE session (
    token_hash BLOB PRIMARY KEY,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
);
