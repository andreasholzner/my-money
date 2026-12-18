-- Recovery codes (US-4): one-time codes that stand in for the second factor's
-- code when the phone is lost. Made and shown once when the second factor is
-- set up; kept only as SHA-256 hashes, so a copy of the ledger does not show
-- them. A code is deleted when a login uses it. Resetting the second factor
-- (deleting its row) deletes them too, so a new setup starts without any.
CREATE TABLE recovery_code (
    code_hash BLOB PRIMARY KEY,
    totp_id   INTEGER NOT NULL DEFAULT 1 REFERENCES totp (id) ON DELETE CASCADE
);
