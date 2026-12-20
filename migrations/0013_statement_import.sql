-- Statements are imported (US-23): what an importer read of each statement
-- it read, and the transactions it added, each leg knowing its statement and
-- what the statement prints of it besides date, amount and text.

-- A recognized statement an importer read, for the account it is filed
-- under: in full, with its number and balances, or not, with why. A
-- statement no importer reads has a row too, `importer` NULL and the
-- importers there were then in `no_importer_among`, so it is read again only
-- once there are others. Gone once the statement is under no account.
CREATE TABLE statement_import (
    document_id  INTEGER PRIMARY KEY REFERENCES document (id),
    account_id   INTEGER NOT NULL REFERENCES account (id),
    -- The importer and its version, as `dnb-1`.
    importer     TEXT,
    -- No importer read it: those there were, as the app lists them.
    no_importer_among TEXT,
    -- Read in full: the number as printed, if any; the balances in whole
    -- minor units of `currency`.
    number       INTEGER,
    currency     TEXT,
    opening      INTEGER,
    closing      INTEGER,
    -- Not read in full: 'layout', or 'line' with the line as printed.
    problem      TEXT CHECK (problem IN ('layout', 'line')),
    problem_line TEXT,
    CHECK ((importer IS NULL) = (no_importer_among IS NOT NULL)),
    CHECK (importer IS NOT NULL OR (currency IS NULL AND problem IS NULL)),
    CHECK (problem IS NULL OR currency IS NULL),
    CHECK (importer IS NULL OR problem IS NOT NULL
        OR (currency IS NOT NULL AND opening IS NOT NULL AND closing IS NOT NULL))
);
CREATE INDEX statement_import_account ON statement_import (account_id);

-- The statement a leg was imported from; NULL for the history.
ALTER TABLE leg ADD COLUMN document_id INTEGER REFERENCES document (id);
CREATE INDEX leg_document ON leg (document_id);
-- What the statement prints of it besides, where present: `YYYY-MM-DD`
-- dates, the other party's IBAN and BIC, a reference, the amount in the
-- currency paid in (whole minor units), the exchange rate as a decimal with
-- a point, the card fee in the account's currency, the bank's own reference.
ALTER TABLE leg ADD COLUMN date_of_use TEXT;
ALTER TABLE leg ADD COLUMN value_date TEXT;
ALTER TABLE leg ADD COLUMN iban TEXT;
ALTER TABLE leg ADD COLUMN bic TEXT;
ALTER TABLE leg ADD COLUMN reference TEXT;
ALTER TABLE leg ADD COLUMN original_amount INTEGER;
ALTER TABLE leg ADD COLUMN original_currency TEXT;
ALTER TABLE leg ADD COLUMN exchange_rate TEXT;
ALTER TABLE leg ADD COLUMN card_fee INTEGER;
ALTER TABLE leg ADD COLUMN archive_reference TEXT;
