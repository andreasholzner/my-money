-- The account's number, or its IBAN if it has no other, as KMyMoney has it
-- (US-18): a statement is filed under the account whose number it prints.
ALTER TABLE account ADD COLUMN number TEXT;

-- The statement archive's documents (US-17, US-18): each PDF is a file in the
-- archive, at `path`, and a row here saying what it is. A statement is filed
-- under the account whose number its own matches, found anew each time:
-- converting again replaces the accounts but not the archive. Its IBAN and
-- period are read from it, so a statement is there once per account and
-- period, and a file once by its bytes.
CREATE TABLE document (
    id            INTEGER PRIMARY KEY,
    path          TEXT    NOT NULL UNIQUE,
    sha256        BLOB    NOT NULL UNIQUE,
    -- The file's name on the device it was uploaded from.
    uploaded_name TEXT    NOT NULL,
    uploaded_at   TEXT    NOT NULL,
    kind          TEXT    NOT NULL CHECK (kind IN ('statement')),
    bank          TEXT    NOT NULL,
    -- As the statement prints it; its IBAN without spaces.
    number        TEXT    NOT NULL,
    iban          TEXT    NOT NULL,
    -- `YYYY-MM-DD`; no start for an account's first statement.
    period_start  TEXT,
    period_end    TEXT    NOT NULL
);
CREATE UNIQUE INDEX document_statement_period
    ON document (iban, ifnull(period_start, ''), period_end);
