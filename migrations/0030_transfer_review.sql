-- Reviewing proposed transfers (US-47). A transfer the owner confirmed, or
-- joined by hand, is a transaction of two imported legs as one the app
-- matched, but `transfer` NULL and `transfer_by_owner` 1: matching leaves
-- it as it is, until the owner undoes it or one of its legs leaves the
-- ledger with its statement.
ALTER TABLE txn ADD COLUMN transfer_by_owner INTEGER NOT NULL DEFAULT 0
    CHECK (transfer_by_owner IN (0, 1));

-- A leg the owner said is no transfer: a proposal rejected, or a transfer
-- undone. It is never matched again, but is income or spending.
ALTER TABLE leg ADD COLUMN not_transfer INTEGER NOT NULL DEFAULT 0
    CHECK (not_transfer IN (0, 1));

-- A leg that is a transfer to or from another of the owner's accounts, its
-- other leg to be found there: set by the owner in the review list
-- (`transfer_to_derived` 0), or derived from what the owner set for its
-- payee (1), worked out anew at each change.
ALTER TABLE leg ADD COLUMN transfer_to INTEGER REFERENCES account (id);
ALTER TABLE leg ADD COLUMN transfer_to_derived INTEGER NOT NULL DEFAULT 0
    CHECK (transfer_to_derived IN (0, 1));

-- What the owner set last for a payee's transactions in one direction
-- (`out` 1 for money going out): a transfer to that account. Gone once the
-- owner gives one of them a category.
CREATE TABLE payee_transfer (
    payee_id   INTEGER NOT NULL REFERENCES payee (id) ON DELETE CASCADE,
    out        INTEGER NOT NULL CHECK (out IN (0, 1)),
    account_id INTEGER NOT NULL REFERENCES account (id),
    PRIMARY KEY (payee_id, out)
);
