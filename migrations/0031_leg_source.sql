-- Where a leg came from (ADR-0010): the history taken over from KMyMoney,
-- a statement it was read from, or the opening balance of an account made
-- from its first statement. A fact, never changed; a leg from a statement
-- is one with its document, and only such a leg. The ledgers so far hold
-- only the converted history and imported statements.
ALTER TABLE leg ADD COLUMN source TEXT NOT NULL DEFAULT 'history'
    CHECK (source IN ('history', 'statement', 'opening')
           AND (source = 'statement') = (document_id IS NOT NULL));
UPDATE leg SET source = 'statement' WHERE document_id IS NOT NULL;
