-- Payees derived from the statement text (US-35). A transaction's payee is
-- derived, `payee_derived` 1, while the owner has not set it: derived anew
-- whenever what the app learns from changes, it never counts as what the
-- owner set. The history's payees are KMyMoney's, 0.
ALTER TABLE txn ADD COLUMN payee_derived INTEGER NOT NULL DEFAULT 0
    CHECK (payee_derived IN (0, 1));

-- The bank whose statement a pair's text is from, as the app names it, so
-- the text is cleaned by that bank's rules; NULL for pairs sent before,
-- which teach nothing until they are sent again.
ALTER TABLE kmymoney_pair ADD COLUMN bank TEXT;
