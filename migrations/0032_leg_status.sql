-- What a leg is as part of a transfer (ADR-0010), set only by the
-- transfers: `plain`, income or spending, nothing said of it; `history`,
-- a leg of a transaction of more than one taken over from KMyMoney;
-- `matched`, a leg of a transfer the app matched; `joined`, of one the
-- owner confirmed or joined; `proposed`, a leg of a proposed transfer;
-- `open`, a transfer to `transfer_to` whose other leg is not matched;
-- `not_transfer`, one the owner said is none. `transfer_to` stays with a
-- leg matched or proposed: what is known of its other account outlives
-- the status, and so does who said it (`transfer_to_derived`).
-- The check held off while the column is filled in, as in 0031.
PRAGMA ignore_check_constraints = ON;
ALTER TABLE leg ADD COLUMN status TEXT NOT NULL DEFAULT 'plain'
    CHECK (status IN ('plain', 'history', 'matched', 'joined', 'proposed', 'open',
                      'not_transfer')
           AND (transfer_to IS NULL OR status IN ('open', 'matched', 'proposed'))
           AND (transfer_to IS NOT NULL OR transfer_to_derived = 0)
           AND (status <> 'open' OR transfer_to IS NOT NULL));
UPDATE leg SET status = (
    SELECT CASE
        WHEN leg.not_transfer = 1 THEN 'not_transfer'
        WHEN txn.transfer_by_owner = 1 THEN 'joined'
        WHEN txn.transfer IS NOT NULL THEN 'matched'
        WHEN EXISTS (SELECT 1 FROM transfer_proposal
                     WHERE leg.id IN (out_leg_id, in_leg_id)) THEN 'proposed'
        WHEN leg.transfer_to IS NOT NULL THEN 'open'
        WHEN leg.source = 'history'
             AND EXISTS (SELECT 1 FROM leg AS other
                         WHERE other.txn_id = leg.txn_id AND other.id <> leg.id) THEN 'history'
        ELSE 'plain'
    END
    FROM txn WHERE txn.id = leg.txn_id);
PRAGMA ignore_check_constraints = OFF;
UPDATE leg SET status = status;
