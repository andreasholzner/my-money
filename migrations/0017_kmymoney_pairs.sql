-- The check against KMyMoney (US-29). A category KMyMoney had is taken over
-- onto an imported transaction of January–March 2025, marked as taken from
-- KMyMoney: `origin` 'kmymoney'. NULL is a category the owner set, or the
-- history's.
ALTER TABLE split ADD COLUMN origin TEXT;

-- Every pair the check found: a statement's transaction, as its importer
-- read it, and KMyMoney's payee and category of it (the category only where
-- it had one alone). Kept to learn payees and categories from (US-35,
-- US-38, US-39); replaced whole by the next check, and gone with the
-- categories and accounts when converting again.
CREATE TABLE kmymoney_pair (
    id             INTEGER PRIMARY KEY,
    account_id     INTEGER NOT NULL REFERENCES account (id),
    -- The booking date, `YYYY-MM-DD`.
    date           TEXT    NOT NULL,
    amount         INTEGER NOT NULL,
    statement_text TEXT    NOT NULL,
    payee          TEXT,
    category_id    INTEGER REFERENCES category (id)
);
