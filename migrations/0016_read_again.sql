-- Statements are read again after the recognizer or an importer changed
-- (US-28): a document the app recognized keeps which recognizer read it and
-- its version, as `dnb-1`, one per bank; the importer's is kept with what it
-- read already. Those recognized so far were read by the first version.
ALTER TABLE document ADD COLUMN recognizer TEXT;
UPDATE document SET recognizer = lower(bank) || '-1' WHERE filing = 'read';
