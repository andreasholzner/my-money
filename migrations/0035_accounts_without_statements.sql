-- Accounts without imported statements (US-80): marked so by the owner on
-- the account's page. A transfer to or from one, found from the other
-- account's statement, books its leg there too, derived; once closed, its
-- remainder is booked as its result, on the day the owner set
-- (`closing_date`) or else that of its last transfer out.
ALTER TABLE account ADD COLUMN without_statements INTEGER NOT NULL DEFAULT 0
    CHECK (without_statements IN (0, 1));
ALTER TABLE account ADD COLUMN closing_date TEXT;

-- The category the owner chose once for every such account's result.
ALTER TABLE ledger ADD COLUMN result_category_id INTEGER
    REFERENCES category (id) ON DELETE SET NULL;

-- Where a leg came from (ADR-0010) may now also be: `derived`, the leg of
-- a transfer on an account without imported statements, derived from the
-- other leg's statement; `result`, such an account's remainder at closing.
-- Neither has a document of its own. SQLite cannot change a column's
-- check: the column is made anew, the documents set aside meanwhile, as
-- the new check holds for its default only on legs without one.
CREATE TEMP TABLE leg_source AS SELECT id, source, document_id FROM leg;
ALTER TABLE leg DROP COLUMN source;
UPDATE leg SET document_id = NULL;
ALTER TABLE leg ADD COLUMN source TEXT NOT NULL DEFAULT 'history'
    CHECK (source IN ('history', 'statement', 'opening', 'derived', 'result')
           AND (source = 'statement') = (document_id IS NOT NULL));
UPDATE leg SET source = leg_source.source, document_id = leg_source.document_id
    FROM leg_source WHERE leg_source.id = leg.id;
DROP TABLE leg_source;
