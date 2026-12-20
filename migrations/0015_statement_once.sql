-- A statement is imported only once (US-27). A recognized statement keeps
-- the day it was issued, `YYYY-MM-DD`, as it prints it: of two statements of
-- an account, the later issued is the newer. Statements filed before have it
-- read from the archive once.
ALTER TABLE document ADD COLUMN issued TEXT;

-- A statement due for import that is set aside, and so not imported: a
-- later issued statement of the account, `replaced_by`, covers its whole
-- period; or its period overlaps in part that of `overlaps`, the account's
-- statement in the ledger. Made anew from the archive whenever the imported
-- statements are brought in line with it, as `statement_import`.
CREATE TABLE statement_set_aside (
    document_id INTEGER PRIMARY KEY REFERENCES document (id),
    replaced_by INTEGER REFERENCES document (id),
    overlaps    INTEGER REFERENCES document (id),
    CHECK ((replaced_by IS NULL) <> (overlaps IS NULL))
);
