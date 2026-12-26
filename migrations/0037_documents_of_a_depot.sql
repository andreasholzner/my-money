-- Whether a recognized bank document is of a depot (US-85, ADR-0013): one
-- that is is filed under the depot of its number only, never under an
-- account whose IBAN holds that number, as the IBAN of a depot's cash
-- account holds the depot's number.
--
-- The rows already there: statements, recognized or filed by hand; bank
-- documents, recognized or filed by hand; documents waiting in the list to
-- file. Each takes 0, which its CHECK accepts: no recognizer so far says a
-- document is of a depot. The depots' documents filed so far, ING Diba's
-- and Union Investment's, stay where they are, as a bank document still
-- finds a depot by its number.
ALTER TABLE document ADD COLUMN of_depot INTEGER NOT NULL DEFAULT 0
    CHECK (of_depot IN (0, 1));
