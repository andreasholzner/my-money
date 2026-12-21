-- Transfers matched (US-44): the two legs of one, each imported from its own
-- account's statement, joined into one transaction, as the history's
-- transfers are. `transfer` 'automatic' while the app matched them: matched
-- anew at the end of each change, as payees are derived (US-35). The
-- transaction keeps the date the money left; the leg that came in keeps its
-- own booking date in `leg.date`, NULL for every other leg, whose date is
-- its transaction's.
ALTER TABLE txn ADD COLUMN transfer TEXT CHECK (transfer IN ('automatic'));
ALTER TABLE leg ADD COLUMN date TEXT;

-- Legs that may be a transfer, where more than one candidate fits one of
-- them (US-44): each pair, to confirm or reject (US-47). Replaced whole each
-- time transfers are matched.
CREATE TABLE transfer_proposal (
    out_leg_id INTEGER NOT NULL REFERENCES leg (id) ON DELETE CASCADE,
    in_leg_id  INTEGER NOT NULL REFERENCES leg (id) ON DELETE CASCADE,
    PRIMARY KEY (out_leg_id, in_leg_id)
);
