-- Payees the owner marked as generic (US-83), such as KMyMoney's
-- "Supermarked", which lumped many shops together: KMyMoney's pairs naming
-- one teach nothing, and the names it had lead nothing to it. A generic
-- payee stays in the ledger without transactions, so the mark is kept.
ALTER TABLE payee ADD COLUMN generic INTEGER NOT NULL DEFAULT 0
    CHECK (generic IN (0, 1));
