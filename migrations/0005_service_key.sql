-- The service key (US-8): one key that lets a program the owner runs, such
-- as the backup binary on the notebook, in without the login, to the routes
-- made for it alone. Made on the settings screen and shown once; kept only as
-- its SHA-256 hash. Making a new one replaces the row, which ends the old key.
CREATE TABLE service_key (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    key_hash   BLOB NOT NULL,
    created_at TEXT NOT NULL
);
