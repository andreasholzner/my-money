-- Where a leg came from (ADR-0010): the history taken over from KMyMoney,
-- a statement it was read from, or the opening balance of an account made
-- from its first statement. A fact, never changed; a leg from a statement
-- is one with its document, and only such a leg. The ledgers so far hold
-- only the converted history and imported statements.
-- ADD COLUMN tests a CHECK against the rows already there, each with the
-- default: a leg from a statement fails until the UPDATE says so. The check
-- is held off for those two statements only, then run on every row.
PRAGMA ignore_check_constraints = ON;
ALTER TABLE leg ADD COLUMN source TEXT NOT NULL DEFAULT 'history'
    CHECK (source IN ('history', 'statement', 'opening')
           AND (source = 'statement') = (document_id IS NOT NULL));
UPDATE leg SET source = 'statement' WHERE document_id IS NOT NULL;
PRAGMA ignore_check_constraints = OFF;
UPDATE leg SET source = source;
