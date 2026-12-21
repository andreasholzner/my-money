-- The first statement of an account with history from KMyMoney is checked
-- against it (US-33): each statement read in full keeps its balance on the
-- last day of the history, 31.12.2024, in whole minor units: its opening
-- balance, plus for one starting before the cutover its transactions booked
-- up to then. NULL for one read before the check, which is read again to
-- keep it, and for one not read in full.
ALTER TABLE statement_import ADD COLUMN at_cutover INTEGER;

-- Whether the account came from KMyMoney with the conversion, rather than
-- being made from a statement: only those have history to check against,
-- even where an account made from a statement starts before the cutover.
-- The accounts there are count as converted; converting again replaces
-- them all.
ALTER TABLE account ADD COLUMN from_kmymoney INTEGER NOT NULL DEFAULT 0
    CHECK (from_kmymoney IN (0, 1));
UPDATE account SET from_kmymoney = 1;
