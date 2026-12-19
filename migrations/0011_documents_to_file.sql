-- Documents the app cannot file by itself are kept and asked about (US-19):
-- a document may now be in no place yet, or filed by the owner by hand. The
-- table is made anew, as SQLite cannot loosen its columns in place.
--
-- `filing` says how a document is filed: 'read', a statement the app
-- recognized, filed under the account whose number its own matches, found
-- anew each time (US-18); 'by_hand', as the owner filed it, under the
-- account of that name, or none; NULL, not filed: it waits in the list to
-- file. A recognized statement whose number belongs to no account, and one
-- filed by hand under an account the ledger has no more, wait there too.
CREATE TABLE document_new (
    id            INTEGER PRIMARY KEY,
    path          TEXT    NOT NULL UNIQUE,
    sha256        BLOB    NOT NULL UNIQUE,
    -- The file's name on the device it was uploaded from.
    uploaded_name TEXT    NOT NULL,
    uploaded_at   TEXT    NOT NULL,
    filing        TEXT    CHECK (filing IN ('read', 'by_hand')),
    kind          TEXT    CHECK (kind IN ('statement', 'bank_document')),
    bank          TEXT,
    -- Read from a recognized statement: its number as printed, its IBAN
    -- without spaces.
    number        TEXT,
    iban          TEXT,
    -- Filed by hand: the account's name, or none.
    account       TEXT,
    -- `YYYY-MM-DD`: a statement's period, no start for an account's first;
    -- a bank document's date.
    period_start  TEXT,
    period_end    TEXT,
    date          TEXT,
    CHECK (filing IS NOT 'read' OR (kind = 'statement' AND bank IS NOT NULL
        AND number IS NOT NULL AND iban IS NOT NULL AND period_end IS NOT NULL)),
    CHECK (filing IS NOT 'by_hand' OR (bank IS NOT NULL AND (
        (kind = 'statement' AND period_end IS NOT NULL AND date IS NULL) OR
        (kind = 'bank_document' AND date IS NOT NULL AND period_end IS NULL))))
);
INSERT INTO document_new (id, path, sha256, uploaded_name, uploaded_at, filing, kind, bank,
                          number, iban, period_start, period_end)
SELECT id, path, sha256, uploaded_name, uploaded_at, 'read', kind, bank,
       number, iban, period_start, period_end
FROM document;
DROP TABLE document;
ALTER TABLE document_new RENAME TO document;
-- A recognized statement is kept once per account and period.
CREATE UNIQUE INDEX document_statement_period
    ON document (iban, ifnull(period_start, ''), period_end);
