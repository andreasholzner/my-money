-- A part of a split transaction has a note of its own (US-42), as the
-- parts of KMyMoney's splits had.
ALTER TABLE split ADD COLUMN note TEXT;
