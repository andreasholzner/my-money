-- Each statement read in full is checked for completeness (US-31): by how
-- much its closing balance differs from its opening balance plus all its
-- transactions, those before the cutover too, in whole minor units; 0 if
-- they add up. NULL for one read before the check, which is read again to
-- check it, and for one not read in full.
ALTER TABLE statement_import ADD COLUMN difference INTEGER;
