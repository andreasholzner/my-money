-- Bank documents are recognized too (US-21): a document the app read may
-- now be a bank document, filed under the account with its number, or under
-- its bank if it names none; it has a type, as may one filed by hand. The
-- table is made anew, as SQLite cannot change its checks in place.
--
-- `document_type`: what a bank document is about, as the app's
-- `DocumentType` codes name it; NULL for a statement, and for a bank
-- document filed by hand without one.
CREATE TABLE document_new (
    id            INTEGER PRIMARY KEY,
    path          TEXT    NOT NULL UNIQUE,
    sha256        BLOB    NOT NULL UNIQUE,
    uploaded_name TEXT    NOT NULL,
    uploaded_at   TEXT    NOT NULL,
    filing        TEXT    CHECK (filing IN ('read', 'by_hand')),
    kind          TEXT    CHECK (kind IN ('statement', 'bank_document')),
    bank          TEXT,
    -- Read from a recognized document: the account's number as printed, and
    -- its IBAN without spaces where it prints one; neither for a bank
    -- document that names no account.
    number        TEXT,
    iban          TEXT,
    -- Filed by hand: the account's name, or none.
    account       TEXT,
    -- `YYYY-MM-DD`: a statement's period, no start for an account's first;
    -- a bank document's date.
    period_start  TEXT,
    period_end    TEXT,
    date          TEXT,
    document_type TEXT    CHECK (document_type IN ('tax_summary', 'fee_statement',
        'depot_report', 'transaction_notice', 'interest_change', 'change_of_terms',
        'terms_and_conditions', 'letter')),
    CHECK (filing IS NOT 'read' OR (bank IS NOT NULL AND (
        (kind = 'statement' AND number IS NOT NULL AND iban IS NOT NULL
            AND period_end IS NOT NULL AND document_type IS NULL) OR
        (kind = 'bank_document' AND date IS NOT NULL AND document_type IS NOT NULL
            AND period_end IS NULL)))),
    CHECK (filing IS NOT 'by_hand' OR (bank IS NOT NULL AND (
        (kind = 'statement' AND period_end IS NOT NULL AND date IS NULL
            AND document_type IS NULL) OR
        (kind = 'bank_document' AND date IS NOT NULL AND period_end IS NULL))))
);
INSERT INTO document_new (id, path, sha256, uploaded_name, uploaded_at, filing, kind, bank,
                          number, iban, account, period_start, period_end, date)
SELECT id, path, sha256, uploaded_name, uploaded_at, filing, kind, bank,
       number, iban, account, period_start, period_end, date
FROM document;
DROP TABLE document;
ALTER TABLE document_new RENAME TO document;
-- A recognized statement is kept once per account and period.
CREATE UNIQUE INDEX document_statement_period
    ON document (iban, ifnull(period_start, ''), period_end);
