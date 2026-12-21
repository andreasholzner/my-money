-- A document filed by hand refers to its account by the account's id, never
-- by its name (ADR-0009), so renaming an account leaves the archive as it is.
-- The name it had when the document was filed is kept beside it, only to say
-- how the document was filed once that account is gone. Documents of an
-- account no account of that name has any more wait in the list to file, as
-- they did.
ALTER TABLE document RENAME COLUMN account TO account_name;
ALTER TABLE document ADD COLUMN account_id INTEGER;
UPDATE document
SET account_id = (SELECT account.id FROM account WHERE account.name = document.account_name)
WHERE account_name IS NOT NULL;
